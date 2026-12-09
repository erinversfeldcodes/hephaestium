defmodule ControlPlane.Sim do
  @moduledoc """
  A simulation of many workers against the real control plane, with faults injected, and an audit
  of the whole history afterwards. See `docs/simulation.md` for the hypotheses, how to run it and
  how to read a result.

  The control plane that runs is the real one: Ecto and the database, leases, scheduling,
  recovery, the executor link's routes (through Plug, not HTTP), the settle pass, the pull
  request record, the notices and the ledger. What stands in is the code host and the tracker
  (`ControlPlane.Sim.GitHub`, which can fail) and the workers (`ControlPlane.Sim.Worker`).

  Time is a count of ticks. The control plane reads the real clock for its leases, so the world's
  clock passing a lease's end is done by moving that lease's end into the past, as a laptop
  closing would let it pass. Every random choice is a pure function of the seed and a label
  (`ControlPlane.Sim.Rng`), so a run repeats its plan: who is given which fate, which calls to
  the code host fail, when a pull request is merged and whether it turns the default branch red.
  What is not repeated is how the concurrent parts interleave, which is the point of running them
  concurrently; the seed and `serial: true` give the plan, and the audit must hold whatever the
  interleaving.
  """

  import Ecto.Query

  alias ControlPlane.{
    DeviceTokens,
    LaterFixes,
    Leases,
    Notices,
    PullRequests,
    Recovery,
    Repo,
    Settle,
    Workloads
  }

  alias ControlPlane.Sim.{Audit, GitHub, Journal, Link, Plants, Report, Rng, Worker}

  @tables ~w(trace_events slot_idle ready_removals later_fixes notice_claims pull_requests events workload_leases workloads device_tokens)

  @defaults %{
    name: "run",
    seed: 1,
    workers: 3,
    tickets: 8,
    epics: 1,
    ticks: 24,
    fault_percent: 15,
    plants: [],
    report_dir: nil,
    max_drain: 60,
    merge_unrecorded: false
  }

  @doc """
  Run a simulation and return its result: `%{config:, violations:, hypotheses:, stats:}`. Options:
  `:seed`, `:workers`, `:tickets` (tickets with a workload each, a third of them with a second),
  `:epics` (each with a delivery raced for), `:ticks`, `:fault_percent` (of the calls to the code
  host that are made to fail), `:plants` (see `ControlPlane.Sim.Plants`), `:report_dir` and
  `:name` (a report is written to the directory when it is given).
  """
  def run(opts \\ []) do
    config = Map.merge(@defaults, Map.new(opts))
    saved = setup!(config)

    try do
      result = execute(config)
      if config.report_dir, do: Report.write(result, config.report_dir)
      if fun = config[:before_teardown], do: fun.(result)
      result
    after
      teardown(saved)
    end
  end

  @doc "Whether a request of the run `ordinal` of `worker` for `workload` is after its lease was ended by the world."
  def lapsed?(worker, workload, ordinal) do
    Enum.any?(
      Journal.all(:lapse),
      &(&1.workload == workload and &1.worker == worker and &1.ordinal == ordinal)
    )
  end

  # --- the world ------------------------------------------------------------------------

  @env [:executor_link, :systems]

  defp setup!(config) do
    Ecto.Adapters.SQL.Sandbox.mode(Repo, :auto)
    clean!()
    Plants.remove()

    saved = for key <- @env, do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :executor_link,
      enabled: true,
      lease_seconds: 120,
      claim_wait_ms: 20,
      reap_ms: 60_000,
      max_requeues: 2
    )

    Application.put_env(:control_plane, :systems, %{
      GitHub.repository() => %{
        tracker: {ControlPlane.Sim.Tracker, GitHub.repository()},
        code_host: {ControlPlane.Sim.CodeHost, GitHub.repository()}
      }
    })

    {:ok, _} = GitHub.start_link(seed: config.seed, fault_percent: config.fault_percent)
    Journal.start()
    Link.start()
    Plants.install(config.plants)
    saved
  end

  defp teardown(saved) do
    # The rows go first: a planted fault leaves rows that the index it removed would refuse.
    clean!()
    Plants.remove()
    Journal.stop()
    if Process.whereis(GitHub), do: Agent.stop(GitHub)

    for {key, value} <- saved do
      case value do
        {:ok, value} -> Application.put_env(:control_plane, key, value)
        :error -> Application.delete_env(:control_plane, key)
      end
    end

    Ecto.Adapters.SQL.Sandbox.mode(Repo, :manual)
  end

  # The ledger refuses to lose a row, and a simulation is a run that is meant to leave none of
  # its rows behind in the test database, where other tests add up what the ledger holds. Its
  # guard is lifted for the length of one transaction, by the owner of the table, and is back
  # when the transaction ends or is undone. Only a database made for tests is ever touched.
  defp clean! do
    {:ok, _} =
      Repo.transaction(fn ->
        Repo.query!("ALTER TABLE spend_entries DISABLE TRIGGER USER")
        Repo.query!("TRUNCATE spend_entries, #{Enum.join(@tables, ", ")} CASCADE")
        Repo.query!("ALTER TABLE spend_entries ENABLE TRIGGER USER")
      end)

    Repo.query!("DELETE FROM oban_jobs")
  end

  defp execute(config) do
    workers = make_workers(config)
    make_workloads(config)

    state = %{
      config: config,
      workers: workers,
      lapses: [],
      responders: [],
      violations: [],
      drain_rounds: 0,
      tick: 0
    }

    state = Enum.reduce(1..config.ticks, state, fn tick, state -> tick(state, tick, false) end)
    state = drain(state)
    reconcile(state)

    truth = GitHub.truth()
    found = Audit.run(truth)
    violations = dedupe(state.violations ++ found)
    Report.build(config, violations, truth, state)
  end

  defp make_workers(config) do
    for id <- 0..(config.workers - 1) do
      {:ok, %{token: token, record: record}} = DeviceTokens.issue(Link.login(), "laptop-#{id}")
      Worker.new(id, token, record.id)
    end
  end

  # One workload for each ticket, and a second for some of them: a ticket is approved again, and
  # the second must wait for the first, since one ticket has one live run.
  defp make_workloads(config) do
    for number <- 1..config.tickets do
      create(config, number)
      if Rng.chance?(config.seed, {:second, number}, 35), do: create(config, number)
    end
  end

  defp create(_config, number, id \\ Ecto.UUID.generate()) do
    {:ok, record} = Workloads.create(document(number, id))
    Journal.add(:created, %{workload: record.id, ticket: number})
    record.id
  end

  defp document(number, id) do
    ControlPlane.Fixtures.workload(id)
    |> put_in(["repository", "owner"], "sim")
    |> put_in(["repository", "name"], "repo")
    |> put_in(["ticket", "number"], Integer.to_string(number))
    |> put_in(["approval", "approvedBy"], Link.login())
  end

  # --- one tick ---------------------------------------------------------------------------

  defp tick(state, n, quiet?) do
    config = state.config
    ctx = %{seed: config.seed, plants: config.plants, quiet?: quiet?}

    state = apply_lapses(state, n)

    state = race_epics(state, n)

    # The sweep runs at the same moment as the workers' requests, as the timer's does.
    stepped =
      [:sweep | state.workers]
      |> Task.async_stream(
        fn
          :sweep ->
            if rem(n, 2) == 0, do: sweep()
            :swept

          worker ->
            Worker.step(worker, n, ctx)
        end,
        max_concurrency: 8,
        timeout: 120_000,
        ordered: true
      )
      |> Enum.map(fn {:ok, result} -> result end)
      |> Enum.reject(&(&1 == :swept))

    workers = Enum.map(stepped, &elem(&1, 0))
    effects = Enum.flat_map(stepped, &elem(&1, 1))

    lapses =
      for {:lapse_in, ticks, who} <- effects, do: {n + ticks, who}

    state = %{state | workers: workers, lapses: state.lapses ++ lapses, tick: n}

    unless :settle_skipped in config.plants, do: settle_pass(n)
    state = if quiet?, do: state, else: merge(state, n)
    state = respond(state, n)
    sampled(state, n)
  end

  defp sweep, do: Leases.reap()

  defp apply_lapses(state, n) do
    {due, later} = Enum.split_with(state.lapses, fn {at, _} -> at <= n end)
    for {_, who} <- due, do: Worker.lapse(who)
    %{state | lapses: later}
  end

  # The scheduled pass that opens pull requests. It runs in a process of its own that the code host
  # may kill in the middle of a call: the claim it made is then left, and the control plane's
  # restart (`ControlPlane.Recovery`) lets it go.
  defp settle_pass(n) do
    if rem(n, 2) == 1 do
      {_pid, ref} =
        spawn_monitor(fn ->
          Process.put(:sim_killable, true)
          exit({:shutdown, Settle.open_pending()})
        end)

      receive do
        {:DOWN, ^ref, :process, _, {:shutdown, results}} ->
          for %{result: result} <- results do
            Journal.add(:settle, %{
              tick: n,
              result: if(result == :ok, do: :opened, else: :refused)
            })
          end

        {:DOWN, ^ref, :process, _, _killed} ->
          Journal.add(:settle_killed, %{tick: n})
          restart()
      end
    end
  end

  # The control plane starts again: what the one before it left claimed is let go and its stale jobs
  # are ended. Nothing runs at the moment it does.
  defp restart do
    started = DateTime.add(DateTime.utc_now(), 1, :second)
    Recovery.release_claims(started)
    Recovery.run(started)
    Recovery.end_stale_jobs(started)
    Journal.add(:restart, %{})
  end

  defp sampled(state, n) do
    found = for v <- Audit.sample(), do: Map.put(v, :tick, n)
    %{state | violations: state.violations ++ found}
  end

  # --- epics: two webhooks and a scheduled pass race on one epic ------------------------------

  defp epic_number(k), do: 900 + k

  defp race_epics(state, n) do
    for k <- 1..state.config.epics//1 do
      cond do
        n == epic_tick(state.config, k) -> deliver_epic(state.config, k)
        n == epic_tick(state.config, k) + 1 -> open_epic(state.config, k)
        true -> :ok
      end
    end

    state
  end

  defp epic_tick(config, k), do: 2 + Rng.int(config.seed, {:epic, k}, max(config.ticks - 6, 1))

  # Three passes that each found the epic undelivered make its delivery at once.
  defp deliver_epic(config, k) do
    number = epic_number(k)
    branch = "epic/#{number}"

    results =
      1..3
      |> Task.async_stream(
        fn _ ->
          case Workloads.create_assembly(
                 document(number, Ecto.UUID.generate()),
                 branch,
                 "Epic ##{number}",
                 "Carries epic ##{number}."
               ) do
            {:ok, record} ->
              Journal.add(:created, %{workload: record.id, ticket: number})
              :made

            {:error, reason} ->
              reason
          end
        end,
        max_concurrency: 3,
        timeout: 60_000
      )
      |> Enum.map(fn {:ok, r} -> r end)

    Journal.add(:race, %{what: :epic_delivery, epic: number, results: results, seed: config.seed})
  end

  # Two webhooks and the scheduled pass each open the pull request of the epic's delivery.
  defp open_epic(config, k) do
    branch = "epic/#{epic_number(k)}"

    ids =
      Repo.all(from w in ControlPlane.Workload, where: w.assembly_branch == ^branch, select: w.id)

    results =
      [:webhook, :webhook, :scheduled]
      |> Task.async_stream(
        fn
          :webhook -> for id <- ids, do: Settle.open_pushed(Workloads.get(id))
          :scheduled -> for %{result: r} <- Settle.open_pending(), do: r
        end,
        max_concurrency: 3,
        timeout: 60_000
      )
      |> Enum.map(fn {:ok, r} -> r end)

    Journal.add(:race, %{what: :epic_open, epic: branch, results: results, seed: config.seed})
  end

  # --- a person merges, and a red default branch is answered -----------------------------------

  defp merge(state, n) do
    seed = state.config.seed

    with true <- Rng.chance?(seed, {:merge, n}, 40),
         [_ | _] = open <- mergeable(state.config) do
      number = Enum.at(open, Rng.int(seed, {:which, n}, length(open)))
      red? = Rng.chance?(seed, {:red, number}, 30)
      {:ok, commit} = GitHub.merge(number, red?)
      Journal.add(:merge, %{tick: n, pull_request: number, red: red?, sha: commit.sha})
      announce_merge(state.config, number)

      if red?, do: %{state | responders: state.responders ++ [{n + 1, commit.sha}]}, else: state
    else
      _ -> state
    end
  end

  # The pull requests a person may merge: those the control plane has recorded as opened. A person
  # who merges one the control plane has not heard of yet (the answer that opened it was lost) is
  # a fault of its own, off by default, because the control plane has no answer to it.
  defp mergeable(%{merge_unrecorded: true}), do: GitHub.open_numbers()

  defp mergeable(_config) do
    known =
      MapSet.new(
        Repo.query!(
          "SELECT (record->'pullRequest'->>'number')::bigint FROM workloads WHERE record->'pullRequest' IS NOT NULL"
        ).rows,
        &hd/1
      )

    Enum.filter(GitHub.open_numbers(), &MapSet.member?(known, &1))
  end

  # Two webhooks and a scheduled pass, or none of them: the poll repairs a delivery that never came.
  defp announce_merge(config, number) do
    if :recording_skipped not in config.plants and Rng.chance?(config.seed, {:hook, number}, 70) do
      [:webhook, :webhook, :scheduled]
      |> Task.async_stream(
        fn
          :webhook -> PullRequests.refresh(GitHub.repository(), number)
          :scheduled -> PullRequests.refresh_due(DateTime.utc_now())
        end,
        max_concurrency: 3,
        timeout: 60_000
      )
      |> Stream.run()
    end
  end

  defp respond(state, n) do
    {due, later} = Enum.split_with(state.responders, fn {at, _} -> at <= n end)

    unless :red_main_ignored in state.config.plants do
      for {_, sha} <- due, do: answer_red(state.config, sha)
    end

    %{state | responders: later}
  end

  # A person answers a red default branch by reverting the merge, or by telling the team once.
  # Three callers may tell at once, as a webhook and two passes would.
  defp answer_red(config, sha) do
    case Rng.pick(config.seed, {:respond, sha}, revert: 60, notice: 40) do
      :revert ->
        GitHub.revert(sha)

      :notice ->
        1..3
        |> Task.async_stream(fn _ -> tell(config, sha) end, max_concurrency: 3, timeout: 60_000)
        |> Stream.run()
    end
  end

  defp tell(config, sha) do
    build = fn _items ->
      {"The default branch is red: main is red at #{sha}",
       "A merge turned it red and nobody reverted it."}
    end

    if :notice_unclaimed in config.plants do
      {title, body} = build.([])
      ControlPlane.Tracker.create_ticket(GitHub.repository(), title, body)
    else
      Notices.tell(GitHub.repository(), 1, [%{key: sha}], "main_red:", build)
    end
  end

  # --- the end of the run --------------------------------------------------------------------

  # The workers go on without faults until nothing is left to do. When none holds anything and a
  # workload is still under way, its holder is dead and the clock runs past its lease.
  defp drain(state) do
    Enum.reduce_while(1..state.config.max_drain, state, fn round, state ->
      n = state.config.ticks + round
      state = tick(state, n, true)
      state = %{state | drain_rounds: round}

      cond do
        quiescent?(state) -> {:halt, state}
        idle?(state) and live_workloads() > 0 -> {:cont, lapse_everything(state, n)}
        true -> {:cont, state}
      end
    end)
  end

  defp idle?(state), do: Enum.all?(state.workers, &(&1.runs == [] and &1.down_until == nil))

  defp quiescent?(state) do
    idle?(state) and state.lapses == [] and
      Repo.aggregate(
        from(w in ControlPlane.Workload,
          where: w.state in ["queued", "preparing", "running", "gating", "pushed", "opening"]
        ),
        :count
      ) == 0
  end

  defp live_workloads do
    Repo.aggregate(
      from(w in ControlPlane.Workload, where: w.state in ["preparing", "running", "gating"]),
      :count
    )
  end

  defp lapse_everything(state, _n) do
    ids = Repo.all(from l in ControlPlane.WorkloadLease, where: l.active, select: l.workload_id)

    Repo.update_all(
      from(l in ControlPlane.WorkloadLease, where: l.active),
      set: [expires_at: DateTime.add(DateTime.utc_now(), -60, :second)]
    )

    Journal.add(:final_lapse, %{workloads: length(ids)})
    sweep()
    state
  end

  # What the passes that repair a missed delivery would do in the hours after: the poll reads every
  # pull request not read for an hour, and the later-fix pass reads the default branch.
  defp reconcile(state) do
    later = DateTime.add(DateTime.utc_now(), 7_200, :second)

    unless :recording_skipped in state.config.plants do
      for _ <- 1..8, do: PullRequests.refresh_due(later)
    end

    for _ <- 1..8, do: LaterFixes.detect([GitHub.repository()])
    :ok
  end

  defp dedupe(violations),
    do: Enum.uniq_by(violations, &{&1.hypothesis, &1.detail})
end
