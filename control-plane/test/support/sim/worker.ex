defmodule ControlPlane.Sim.Worker do
  @moduledoc """
  A simulated executor: a token and a plan. Each tick it does one thing for each run it holds,
  or claims when it holds none, by the same requests the real executor makes (claim, events,
  heartbeat, record) through `ControlPlane.Sim.Link`.

  What happens to each run is its fate, drawn from the seed and the worker's claim number so the
  plan repeats: a clean run, a push that never gets its pull request opened, a worker that dies
  after claiming or in the middle of a run, one that goes silent and returns late, one whose
  record is sent twice at once, one whose lease ends while a gate runs, and one that claims
  twice at once. A worker that dies is back some ticks later with the same token and no memory.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, WorkloadLease}
  alias ControlPlane.Sim.{Journal, Link, Rng}

  @fates [
    clean: 49,
    push_no_pr: 12,
    die_after_claim: 8,
    silent_late: 8,
    crash_mid: 7,
    double_record: 6,
    gate_lapse: 6,
    lost_connection: 6
  ]

  @steps %{
    clean: [:begin, :beat, :finish_ok, :record],
    push_no_pr: [:begin, :delivery, :finish_pushed, :record_pushed],
    die_after_claim: [:die],
    crash_mid: [:begin, :die],
    silent_late: [:begin, {:sleep, 3}, :finish_ok, :record],
    double_record: [:begin, :finish_ok, :record_twice],
    gate_lapse: [:begin, :gate, :lapse_now, :gate_end],
    lost_connection: [:begin_twice, :finish_ok, :record_retry]
  }

  @doc "The fates, with their weights."
  def fates, do: @fates

  @doc "A worker that holds nothing."
  def new(id, token, token_id),
    do: %{id: id, token: token, token_id: token_id, claims: 0, down_until: nil, runs: []}

  @doc """
  One tick of a worker. Returns the worker and what the world must do because of it, as a list of
  `{:lapse_in, ticks, workload}` (a lease that nobody renews ends after that many ticks).
  """
  def step(%{down_until: until} = worker, tick, ctx) when is_integer(until) do
    if tick >= until, do: step(%{worker | down_until: nil}, tick, ctx), else: {worker, []}
  end

  def step(worker, tick, ctx) do
    {runs, effects, worker} =
      Enum.reduce(worker.runs, {[], [], worker}, fn run, {kept, effects, worker} ->
        case advance(worker, run, tick, ctx) do
          {:cont, run, more} ->
            {kept ++ [run], effects ++ more, worker}

          {:done, more} ->
            {kept, effects ++ more, worker}

          {:die, more} ->
            {[], effects ++ more,
             %{worker | down_until: tick + 2 + Rng.int(ctx.seed, {:down, worker.id, tick}, 3)}}
        end
      end)

    worker = %{worker | runs: runs}

    if worker.runs == [] and worker.down_until == nil,
      do: claim(worker, tick, ctx, effects),
      else: {worker, effects}
  end

  # --- claiming -------------------------------------------------------------------------

  defp claim(worker, tick, ctx, effects) do
    ordinal = worker.claims
    twice? = not ctx.quiet? and Rng.chance?(ctx.seed, {:twice, worker.id, ordinal}, 5)
    asked = if twice?, do: 2, else: 1

    answers =
      1..asked
      |> Task.async_stream(fn index -> ask(worker, index, tick, ctx) end,
        max_concurrency: 2,
        timeout: 60_000
      )
      |> Enum.map(fn {:ok, answer} -> answer end)

    runs =
      for {:granted, workload, ticket, seq} <- answers do
        fate = fate(ctx, worker, ordinal, twice?)
        journal_claim(worker, tick, workload, ticket, fate, twice?)
        new_run(workload, ticket, seq, fate, ordinal, ctx)
      end

    {%{worker | claims: ordinal + 1, runs: runs}, effects}
  end

  defp ask(worker, index, tick, ctx) do
    if :branch_rule_bypassed in ctx.plants and worker.id == 0 and index == 1 do
      case ControlPlane.Sim.Plants.rogue_claim(worker.token_id) do
        {:ok, id, ticket, seq} -> {:granted, id, ticket, seq}
        :none -> ask_properly(worker, tick)
      end
    else
      ask_properly(worker, tick)
    end
  end

  defp ask_properly(worker, tick) do
    case Link.request(worker.token, "/worker/claim") do
      %{status: 200, body: %{"workload" => %{"id" => id} = doc, "nextSequence" => seq}} ->
        {:granted, id, doc["ticket"]["number"], seq}

      %{status: status} ->
        Journal.add(:claim, %{worker: worker.id, tick: tick, status: status, workload: nil})
        :none
    end
  end

  defp fate(_ctx, _worker, _ordinal, true), do: :clean

  defp fate(%{quiet?: true}, _worker, _ordinal, _twice), do: :clean

  defp fate(ctx, worker, ordinal, false),
    do: Rng.pick(ctx.seed, {:fate, worker.id, ordinal}, @fates)

  defp journal_claim(worker, tick, workload, ticket, fate, twice?) do
    Journal.add(:claim, %{
      worker: worker.id,
      tick: tick,
      status: 200,
      workload: workload,
      ticket: ticket,
      fate: fate,
      twice: twice?
    })
  end

  defp new_run(workload, ticket, seq, fate, ordinal, ctx) do
    %{
      workload: workload,
      ordinal: ordinal,
      ticket: ticket,
      fate: fate,
      seq: seq,
      steps: Map.fetch!(@steps, fate),
      sleep_until: nil,
      amount: amount(ctx.seed, workload)
    }
  end

  defp amount(seed, workload), do: (1 + Rng.int(seed, {:cost, workload}, 900)) / 100

  # --- one step of a run ----------------------------------------------------------------

  defp advance(_worker, %{sleep_until: until} = run, tick, _ctx)
       when is_integer(until) and tick < until,
       do: {:cont, run, []}

  defp advance(worker, run, tick, ctx) do
    [step | rest] = run.steps
    run = %{run | steps: rest, sleep_until: nil}
    act(step, worker, run, tick, ctx)
  end

  defp act(:die, worker, run, _tick, ctx),
    do: {:die, [{:lapse_in, 1 + Rng.int(ctx.seed, {:lapse, run.workload}, 2), who(worker, run)}]}

  defp act({:sleep, ticks}, worker, run, tick, _ctx),
    do: {:cont, %{run | sleep_until: tick + ticks}, [{:lapse_in, 1, who(worker, run)}]}

  defp act(:lapse_now, worker, run, _tick, _ctx) do
    lapse(who(worker, run))
    next(run, [])
  end

  defp act(:begin, worker, run, tick, _ctx),
    do: send_events(worker, run, tick, [%{"started" => %{"executorVersion" => "0.0.0"}}, ws()])

  # The answer was lost, so the worker sends the same events again: the control plane keeps them once.
  defp act(:begin_twice, worker, run, tick, _ctx),
    do:
      send_events(
        worker,
        run,
        tick,
        [%{"started" => %{"executorVersion" => "0.0.0"}}, ws()],
        2
      )

  defp act(:delivery, worker, run, tick, _ctx),
    do: send_events(worker, run, tick, [%{"deliveryBegan" => %{}}])

  defp act(:gate, worker, run, tick, _ctx),
    do: send_events(worker, run, tick, [%{"gateStarted" => %{"name" => "format"}}])

  defp act(:gate_end, worker, run, tick, _ctx),
    do:
      send_events(worker, run, tick, [
        %{"gateFinished" => %{"name" => "format", "result" => %{"outcome" => "passed"}}}
      ])

  defp act(:finish_ok, worker, run, tick, _ctx),
    do: send_events(worker, run, tick, [finished("OUTCOME_COMPLETED")])

  defp act(:finish_pushed, worker, run, tick, _ctx),
    do: send_events(worker, run, tick, [finished("OUTCOME_PUSHED_WITHOUT_PULL_REQUEST")])

  defp act(:beat, worker, run, tick, _ctx) do
    result = Link.request(worker.token, "/worker/workloads/#{run.workload}/heartbeat")
    answered(worker, run, tick, "heartbeat", result, 0)
  end

  defp act(:record, worker, run, tick, ctx), do: record(worker, run, tick, ctx, 1, false)
  defp act(:record_pushed, worker, run, tick, ctx), do: record(worker, run, tick, ctx, 1, true)
  defp act(:record_twice, worker, run, tick, ctx), do: record(worker, run, tick, ctx, 2, false)

  defp act(:record_retry, worker, run, tick, ctx),
    do: record(worker, run, tick, ctx, 2, false, :one_after_another)

  defp ws,
    do: %{"workspaceReady" => %{"path" => "/work/w", "commit" => String.duplicate("a", 40)}}

  defp finished(outcome), do: %{"finished" => %{"outcome" => outcome, "reason" => ""}}

  defp send_events(worker, run, tick, kinds, times \\ 1) do
    events =
      kinds
      |> Enum.with_index(run.seq)
      |> Enum.map(fn {kind, sequence} ->
        Map.merge(
          %{
            "workloadId" => run.workload,
            "sequence" => Integer.to_string(sequence),
            "time" => DateTime.to_iso8601(DateTime.utc_now())
          },
          kind
        )
      end)

    result =
      Enum.reduce(1..times, nil, fn _, _ ->
        result =
          Link.request(worker.token, "/worker/workloads/#{run.workload}/events", %{events: events})

        journal_request(worker, run, tick, "events", result, length(events))
        result
      end)

    run = %{run | seq: run.seq + length(events)}
    next_or_drop(run, result)
  end

  defp record(worker, run, tick, ctx, copies, pushed?, how \\ :at_once) do
    body = %{
      "outcome" =>
        if(pushed?, do: "OUTCOME_PUSHED_WITHOUT_PULL_REQUEST", else: "OUTCOME_COMPLETED"),
      "costs" => [
        %{
          "unit" => "COST_UNIT_USD",
          "amount" => run.amount,
          "source" => "SOURCE_REPORTED_BY_RUNTIME"
        }
      ]
    }

    body =
      if pushed?,
        do:
          Map.put(body, "pushedBranch", %{
            "branch" => "sim/t#{run.ticket}-#{String.slice(run.workload, 0, 8)}",
            "title" => "Work on ticket #{run.ticket}",
            "body" => "Made by a simulated run."
          }),
        else: body

    send_record = fn _ ->
      Link.request(worker.token, "/worker/workloads/#{run.workload}/record", body)
    end

    results =
      case how do
        :at_once ->
          1..copies
          |> Task.async_stream(send_record, max_concurrency: copies, timeout: 60_000)
          |> Enum.map(fn {:ok, result} -> result end)

        :one_after_another ->
          Enum.map(1..copies, send_record)
      end

    Enum.each(results, fn result ->
      journal_request(worker, run, tick, "record", result, 0)

      if result.status == 200 do
        Journal.add(:record_accepted, %{workload: run.workload, amount: run.amount})

        if :spend_written_twice in ctx.plants,
          do: ControlPlane.Sim.Plants.spend_twice(run.workload)
      end
    end)

    {:done, []}
  end

  # What a worker does with an answer: it goes on if the lease is good, and gives the run up if
  # the control plane says it does not hold it.
  defp answered(worker, run, tick, op, result, count) do
    journal_request(worker, run, tick, op, result, count)
    next_or_drop(run, result)
  end

  defp next_or_drop(run, %{status: 200}), do: next(run, [])
  defp next_or_drop(_run, _result), do: {:done, []}

  defp next(%{steps: []}, effects), do: {:done, effects}
  defp next(run, effects), do: {:cont, run, effects}

  defp journal_request(worker, run, tick, op, result, count) do
    refused? = ControlPlane.Sim.lapsed?(worker.id, run.workload, run.ordinal)

    Journal.add(:request, %{
      worker: worker.id,
      tick: tick,
      op: op,
      workload: run.workload,
      status: result.status,
      accepted: if(result.status == 200, do: count, else: 0),
      ok_after_expiry: refused? and result.status == 200
    })
  end

  # Who held a lease: enough to end it, and to say afterwards that a request of that run is late.
  defp who(worker, run),
    do: %{
      worker: worker.id,
      token_id: worker.token_id,
      workload: run.workload,
      ordinal: run.ordinal
    }

  @doc "The world's clock passes the end of the lease that `who` held."
  def lapse(%{worker: worker, token_id: token_id, workload: workload, ordinal: ordinal}) do
    {count, _} =
      Repo.update_all(
        from(l in WorkloadLease,
          where: l.workload_id == ^workload and l.active and l.token_id == ^token_id
        ),
        set: [expires_at: DateTime.add(DateTime.utc_now(), -60, :second)]
      )

    if count == 1,
      do: Journal.add(:lapse, %{workload: workload, worker: worker, ordinal: ordinal})

    count
  end
end
