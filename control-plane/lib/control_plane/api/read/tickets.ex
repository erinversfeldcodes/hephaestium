defmodule ControlPlane.Api.Read.Tickets do
  @moduledoc """
  The board and a ticket's page: the tickets by most recent activity, what each is waiting for, and
  the one ticket with its workloads, its spend and what it needs. Nothing here writes.
  """

  import ControlPlane.WorkloadState, only: [is_failed: 1]
  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.Api.Read.Questions
  alias ControlPlane.Api.Read.Workload, as: WorkloadRead

  alias ControlPlane.{
    Account,
    Clock,
    DeviceTokens,
    PullRequests,
    Repo,
    Scheduling,
    Stalled,
    WaitingTickets,
    Workload,
    WorkloadView,
    Workloads
  }

  # The kinds a run's document can ask for, in the order they take precedence; the board's SQL
  # reads this list.
  @kinds ControlPlane.WorkloadKind.fields()

  @doc """
  The board's tickets, the most recently active first: each with its title, how many workloads
  it has had and the latest of them with its state, and its pull request (number, address, state and the
  state of its checks, as last recorded) or nil when it has none. Nothing here reads the code host. An approved ticket with no workload yet is
  among them with no `latest` and no workloads. A ticket that waits, with no workload or with a
  queued one, has `waiting`: since when, and for a queued workload whether no worker has
  claimed it, which is so when no executor of the ticket's approver is connected. A time the
  control plane does not hold is nil, and the age is unknown.

  Each carries `runs` (its workloads, oldest first, with kind, state, lens and time: what the
  board draws a track from), `spend_usd`, and `needs`: `%{kind: "question", text: ...}` for a
  question waiting, `%{kind: "cancelled"}` for one whose newest run was cancelled with nothing
  else queued or going, `%{kind: "hand_over", text: ..., checks: [...], answer: ...}` for a pull
  request settle handed to a person and left open (with who answered it, once someone has),
  `%{kind: "failure", step: ..., runs: n}` for a ticket whose latest run
  failed and nothing has restarted (the gate it stopped at, or the run's kind, and how many runs
  in a row stopped there), or nil when it needs no person.
  """
  @spec tickets(non_neg_integer(), non_neg_integer()) :: [map()]
  def tickets(limit, offset) do
    watched = watched()
    rows = with_workloads(limit + offset, watched)
    waiting = for w <- WaitingTickets.list(limit + offset, watched), do: waiting_ticket(w)

    page =
      rows
      |> join_waiting(waiting)
      |> Enum.sort_by(& &1.sort_at, {:desc, DateTime})
      |> Enum.drop(offset)
      |> Enum.take(limit)

    connected =
      for %{waiting: %{approved_by: login, no_worker: :unknown}} <- page,
          is_binary(login),
          uniq: true,
          into: %{},
          do: {login, DeviceTokens.connected?(login)}

    keys = for row <- page, do: {row.repository, row.number}
    pulls = PullRequests.for_tickets(keys)
    runs = runs_of(keys)
    spent = spent_usd(keys)
    asked = for q <- Questions.questions(), into: %{}, do: {{q.repository, q.ticket}, q.question}
    held = held_of(keys)
    approved = approved_at_of(keys)

    Enum.map(page, fn row ->
      key = {row.repository, row.number}
      row_runs = Map.get(runs, key, [])

      row
      |> Map.delete(:sort_at)
      |> Map.update!(:waiting, &worker_known(&1, connected))
      |> Map.put(:pull_request, pulls[key])
      |> Map.put(:approved_at, approved[key])
      |> Map.put(:merged_at, merged_at(pulls[key]))
      |> Map.put(:runs, Enum.map(row_runs, &Map.drop(&1, [:settled, :reason, :hand_over])))
      |> Map.put(:spend_usd, Map.get(spent, key, 0.0))
      |> Map.put(:needs, needs(row, asked[key], row_runs, pulls[key]))
      |> Map.put(:held, held[key])
    end)
    |> with_stalled(keys)
  end

  # A ticket that is waiting with nothing happening, as `ControlPlane.Stalled` reads it, or nil.
  defp with_stalled(rows, keys) do
    activity = activity_of(keys)
    workers = workers_of_approvers(for row <- rows, do: row.waiting && row.waiting.approved_by)

    for row <- rows do
      key = {row.repository, row.number}

      stalled =
        Stalled.finding(%{
          needs: row.needs,
          settled: not is_nil(row.settled_at),
          waiting: row.waiting,
          held: row.held,
          latest_state: row.latest && row.latest.state,
          pull_request: row.pull_request,
          workers: Map.get(workers, row.waiting && row.waiting.approved_by, []),
          activity: activity[key]
        })

      Map.put(row, :stalled, stalled)
    end
  end

  # The device tokens of each login named, so that the page reads them once.
  defp workers_of_approvers(logins) do
    for login <- Enum.uniq(logins),
        is_binary(login),
        into: %{},
        do: {login, DeviceTokens.working(login)}
  end

  # When something last happened to each ticket: an event of any of its workloads, or a workload
  # made, started, claimed, finished, reported or settled, or its pull request changing.
  defp activity_of([]), do: %{}

  defp activity_of(keys) do
    worked =
      Repo.all(
        from w in Workloads.for_tickets(Workload, keys),
          group_by: [w.repository, w.ticket_number],
          select:
            {w.repository, w.ticket_number,
             max(
               fragment(
                 "greatest(?, ?, ?, ?, ?, ?)",
                 w.inserted_at,
                 w.started_at,
                 w.claimed_at,
                 w.finished_at,
                 w.reported_at,
                 w.settled_at
               )
             )}
      )

    evented =
      Repo.all(
        from e in ControlPlane.Event,
          join: w in subquery(Workloads.for_tickets(Workload, keys)),
          on: w.id == e.workload_id,
          group_by: [w.repository, w.ticket_number],
          select: {w.repository, w.ticket_number, max(e.time)}
      )

    pulled =
      for {key, %{changed_at: %DateTime{} = at}} <- PullRequests.for_tickets(keys), into: %{} do
        {key, at}
      end

    for {repository, number, at} <-
          worked ++ evented ++ Enum.map(pulled, fn {{r, n}, at} -> {r, n, at} end),
        at != nil,
        reduce: %{} do
      latest -> Map.update(latest, {repository, number}, Clock.utc(at), &later(&1, Clock.utc(at)))
    end
  end

  # When the pull request merged, as a time a client can read, or nil while it has not.
  defp merged_at(%{merged_at: %DateTime{} = at}), do: Clock.utc(at)

  defp merged_at(_), do: nil

  # When each ticket was last approved: a person's approval starts the work and a new one starts
  # it again, so the latest is the one the elapsed time is counted from.
  defp approved_at_of([]), do: %{}

  defp approved_at_of(keys) do
    Repo.all(
      from w in Workloads.for_tickets(Workload, keys),
        group_by: [w.repository, w.ticket_number],
        select:
          {w.repository, w.ticket_number,
           max(fragment("?->'approval'->>'approvedAt'", w.workload))}
    )
    |> Map.new(fn {repository, number, at} -> {{repository, number}, at} end)
  end

  @doc """
  The tickets that count against the limit on open ones, how many of them are being worked
  and how many wait on a person, and the limit for the workers connected now.
  """
  @spec schedule() :: map()
  def schedule do
    keys = MapSet.to_list(Scheduling.open_tickets())
    runs = runs_of(keys)
    pulls = PullRequests.for_tickets(keys)
    asked = for q <- Questions.questions(), into: %{}, do: {{q.repository, q.ticket}, q.question}

    going = Workloads.under_way(keys)

    # In flight is work waiting or running, or a pull request waiting on its checks or reviews.
    # Every other open ticket waits on a person, if only to be closed or tried again.
    needing =
      Enum.count(keys, fn key ->
        # What holds a judged ticket open is for the board's row, not for the count.
        row = %{settled_at: nil, waiting: nil}
        waiting_on_pull? = match?(%{state: "open"}, pulls[key])

        needs(row, asked[key], Map.get(runs, key, []), pulls[key]) != nil or
          (key not in going and not waiting_on_pull?)
      end)

    %{
      open: length(keys),
      limit: Scheduling.limit(Scheduling.slots()),
      needs_you: needing,
      in_flight: length(keys) - needing
    }
  end

  # Why each of these tickets' waiting work is not being done, where something holds it.
  defp held_of([]), do: %{}

  defp held_of(keys) do
    repositories = keys |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
    numbers = keys |> Enum.map(&elem(&1, 1)) |> Enum.uniq()
    wanted = MapSet.new(keys)

    queued =
      Repo.all(
        from w in Workloads.for_tickets(Workload, keys),
          where: w.state == "queued" and not review?(w.workload)
      )

    context = Scheduling.context()

    limited =
      for w <- queued, reason = Scheduling.held(w, context), into: %{} do
        {{w.repository, w.ticket_number}, reason}
      end

    blocked =
      Repo.all(
        from b in ControlPlane.TicketBlock,
          where: b.repository in ^repositories and b.blocked in ^numbers,
          order_by: [asc: b.blocker],
          select: {{b.repository, b.blocked}, b.blocker}
      )
      |> Enum.group_by(&elem(&1, 0), &"##{elem(&1, 1)}")
      |> Map.new(fn {key, blockers} -> {key, "waits for " <> Enum.join(blockers, ", ")} end)

    blocked |> Map.merge(limited) |> Map.filter(fn {key, _} -> MapSet.member?(wanted, key) end)
  end

  # The repositories the control plane watches. A ticket of any other repository is not on the
  # board: its repository may be deleted or no longer served, and nothing will ever settle it.
  defp watched, do: ControlPlane.Intake.repositories()

  # A ticket is one row. One that has workloads and waits again keeps its latest workload,
  # count, runs and spend, and takes the waiting that the approval gives; one that has no
  # workload is the waiting row alone.
  defp join_waiting(rows, waiting) do
    by_key = Map.new(waiting, &{{&1.repository, &1.number}, &1})
    started = MapSet.new(rows, &{&1.repository, &1.number})

    joined =
      Enum.map(rows, fn row ->
        case by_key[{row.repository, row.number}] do
          nil ->
            row

          wait ->
            %{row | waiting: wait.waiting, sort_at: later(row.sort_at, wait.sort_at)}
        end
      end)

    joined ++ Enum.reject(waiting, &MapSet.member?(started, {&1.repository, &1.number}))
  end

  defp later(a, b), do: if(DateTime.compare(a, b) == :lt, do: b, else: a)

  # What a person is asked for on a ticket: the question a run stopped to ask, or the step a run
  # failed at when nothing has started a run since. A settled ticket, one that waits, one whose
  # pull request ended, and one that needs nothing, carry nil.
  defp needs(row, question, runs, pull) do
    # A merged ticket judged and still open waits on a person, whatever else says it is done.
    case runs |> Enum.reverse() |> Enum.find(&(&1.kind == "completeness")) do
      %{state: "completed", verdict: verdict, settled: false} when is_binary(verdict) ->
        %{kind: "verdict", verdict: verdict, holding: holding(row)}

      _ ->
        handed_over(runs, pull) || unjudged_needs(row, question, runs, pull)
    end
  end

  # A pull request settle handed to a person is settled, and open, and is theirs to answer: it is
  # never read as shipped. Only the ticket's newest run of its own says so, so a later run, a
  # re-approval or a revision answers it.
  defp handed_over(runs, pull) do
    case runs |> Enum.reverse() |> Enum.find(&(&1.kind != "review")) do
      %{hand_over: %{} = handed} = latest ->
        if ControlPlane.HandOver.open?(latest, pull) do
          %{
            kind: "hand_over",
            text: handed["text"],
            checks: List.wrap(handed["names"]),
            answer: ControlPlane.HandOver.answered(handed)
          }
        end

      _ ->
        nil
    end
  end

  # What keeps a judged ticket open, as its comment says, from the verdict the run kept.
  defp holding(%{repository: repository, number: number}) do
    # Only what the reasons are made from is read: not the whole of either document.
    latest =
      repository
      |> Workloads.for_ticket(number,
        workload: ["ticket", "runtime"],
        present: ["completeness"],
        record: ["completeness"]
      )
      |> Enum.filter(&(&1.state == "completed" and is_map(&1.workload["completeness"])))
      |> List.last()

    case latest do
      %Workload{record: %{"completeness" => verdict}} = workload when is_map(verdict) ->
        ControlPlane.CompletenessComment.holding(verdict,
          epic: ControlPlane.Evaluations.epic?(workload),
          enabled: ControlPlane.Evaluations.closing?(repository),
          uncalibrated: ControlPlane.Evaluations.uncalibrated?(workload)
        )

      _ ->
        []
    end
  end

  defp holding(_), do: []

  defp unjudged_needs(%{settled_at: settled}, _question, _runs, _pull)
       when not is_nil(settled),
       do: nil

  defp unjudged_needs(row, question, runs, pull) do
    case {question, Enum.reverse(runs)} do
      {text, _} when is_binary(text) and text != "" ->
        %{kind: "question", text: text |> Account.clean() |> String.trim()}

      # Approved again and waiting for a worker or for a blocker: the earlier failure was
      # answered by the approval, and a person has nothing to do until a run starts.
      {_, _} when not is_nil(row.waiting) ->
        nil

      # The pull request ended, merged or closed: there is nothing left for a person to retry.
      {_, _} when is_map(pull) and pull.state in ["merged", "closed"] ->
        nil

      {_, [%{state: state} = latest | earlier]} when is_failed(state) ->
        same =
          Enum.take_while(
            earlier,
            &(&1.state in ControlPlane.WorkloadState.failed() and
                &1.failed_gate == latest.failed_gate and
                &1.kind == latest.kind)
          )

        %{
          kind: "failure",
          step: latest.failed_gate || latest.kind,
          runs: 1 + length(same),
          reason: latest.reason
        }

      {_, newest_first} ->
        if cancelled_and_stopped?(newest_first), do: %{kind: "cancelled"}, else: nil
    end
  end

  # A cancelled run restarts nothing by itself, so when the newest of the ticket's own runs
  # was cancelled and none is queued or going, only a person moves it on.
  defp cancelled_and_stopped?(runs) do
    case Enum.reject(runs, &(&1.kind == "review")) do
      [%{state: "cancelled"} | _] -> Enum.all?(runs, &(&1.state in Workloads.terminal_states()))
      _ -> false
    end
  end

  # Each ticket's workloads, oldest first, as far as the board needs to place a ticket on its
  # track: their kind, state, lens and when they were made, and the gate a failed one stopped at
  # (nil when it stopped at none).
  defp runs_of([]), do: %{}

  defp runs_of(keys) do
    Repo.all(
      from w in Workloads.for_tickets(Workload, keys),
        order_by: [asc: w.inserted_at, asc: w.id],
        select: %{
          repository: w.repository,
          number: w.ticket_number,
          state: w.state,
          at: w.inserted_at,
          kind:
            fragment(
              "(select k from unnest(?::text[]) with ordinality as t(k, n) where jsonb_exists(?, k) order by n limit 1)",
              type(^@kinds, {:array, :string}),
              w.workload
            ),
          lens: fragment("?->'review'->>'lens'", w.workload),
          verdict: fragment("?->'completeness'->>'verdict'", w.record),
          settled: not is_nil(w.settled_at),
          hand_over: w.hand_over,
          reason: w.reason,
          failed_gate:
            fragment(
              """
              (select g->>'name'
                 from jsonb_array_elements(case when jsonb_typeof(? -> 'gates') = 'array' then ? -> 'gates' else '[]'::jsonb end)
                      with ordinality as e(g, n)
                where g->>'name' is not null
                  and g->'result'->>'outcome' in ('failed', 'timed out', 'timed_out')
                order by n limit 1)
              """,
              w.record,
              w.record
            )
        }
    )
    |> Enum.group_by(&{&1.repository, &1.number}, fn w ->
      %{
        kind: w.kind || "implementation",
        state: w.state,
        lens: w.lens,
        at: Clock.utc(w.at),
        verdict: w.verdict,
        settled: w.settled,
        hand_over: w.hand_over,
        reason: w.reason,
        failed_gate: w.failed_gate
      }
    end)
  end

  defp spent_usd([]), do: %{}

  defp spent_usd(keys) do
    Repo.all(
      from e in Workloads.for_tickets(ControlPlane.SpendEntry, keys),
        where: e.unit == "usd",
        group_by: [e.repository, e.ticket_number],
        select: {{e.repository, e.ticket_number}, coalesce(sum(e.amount), 0.0)}
    )
    |> Map.new(fn {key, usd} -> {key, usd * 1.0} end)
  end

  defp worker_known(%{no_worker: :unknown, approved_by: login} = waiting, connected),
    do: %{waiting | no_worker: not Map.get(connected, login, false)}

  defp worker_known(waiting, _connected), do: waiting

  defp waiting_ticket(w) do
    %{
      repository: w.repository,
      number: w.ticket_number,
      title: w.title,
      workloads: 0,
      settled_at: nil,
      latest: nil,
      waiting: %{since: w.approved_at, approved_by: w.approved_by, no_worker: false},
      sort_at: w.approved_at
    }
  end

  defp with_workloads(limit, watched) do
    Workloads.latest_run_of_each_ticket(watched, limit)
    |> Enum.map(fn row ->
      %{
        repository: row.repository,
        number: row.number,
        title: row.title,
        workloads: row.workloads,
        settled_at: row.settled_at,
        latest: %{
          id: row.id,
          state: row.state,
          kind: row.kind || "implementation",
          at: row.inserted_at
        },
        waiting: queued(row),
        sort_at: Clock.utc(row.inserted_at)
      }
    end)
  end

  # A queued workload is waiting for a worker; whether any executor of its approver is
  # connected is read once for the page, after it is cut.
  defp queued(%{state: "queued", approver: approver, inserted_at: at}),
    do: %{since: Clock.utc(at), approved_by: approver, no_worker: :unknown}

  defp queued(_row), do: nil

  @doc "A ticket's workloads, oldest first, or nil when it has none."
  @spec ticket(String.t(), integer()) :: map() | nil
  def ticket(repository, number) do
    case Workloads.for_ticket(repository, number) do
      [] ->
        nil

      [first | _] = workloads ->
        spends = ControlPlane.Spend.by_workload(repository, number)
        workers = workers_of(Enum.map(workloads, & &1.id))
        pull = PullRequests.for_tickets([{repository, number}])[{repository, number}]

        %{
          repository: repository,
          number: number,
          title: WorkloadView.ticket_title(first),
          url: WorkloadView.ticket_url(first),
          workloads: Enum.map(workloads, &(&1 |> with_spend(spends) |> with_worker(workers))),
          pull_request: pull,
          needs: ticket_needs(repository, number, workloads, pull),
          approved_at: approved_at_of([{repository, number}])[{repository, number}],
          merged_at: merged_at(pull),
          paths: paths_of(workloads),
          held: held_of([{repository, number}])[{repository, number}],
          stalled: stalled_page(repository, number, workloads, pull),
          follow_ups: ControlPlane.FollowUps.for_ticket(repository, number),
          spend: ControlPlane.Spend.ticket(repository, number)
        }
    end
  end

  # The ticket page's finding, from the same facts as the board's row.
  defp stalled_page(repository, number, workloads, pull) do
    key = {repository, number}
    latest = List.last(workloads)
    approver = get_in(latest.workload, ["approval", "approvedBy"])

    waiting =
      if latest.state == "queued",
        do: %{since: Clock.utc(latest.inserted_at), approved_by: approver},
        else: nil

    Stalled.finding(%{
      needs: ticket_needs(repository, number, workloads, pull),
      settled: not is_nil(latest.settled_at),
      waiting: waiting,
      held: held_of([key])[key],
      latest_state: latest.state,
      pull_request: pull,
      workers: if(waiting && approver, do: DeviceTokens.working(approver), else: []),
      activity: activity_of([key])[key]
    })
  end

  # The paths the ticket may change, as its latest run of a change carries them: fixed when that run
  # was made. A ticket that names none has an empty list.
  defp paths_of(workloads) do
    changes =
      Enum.filter(
        workloads,
        &(ControlPlane.WorkloadKind.of(&1.workload) in ["implementation", "revision"])
      )

    case get_in(List.last(changes, List.last(workloads)).workload, ["ticket", "changePaths"]) do
      paths when is_list(paths) -> Enum.filter(paths, &is_binary/1)
      _ -> []
    end
  end

  # The name of the device that holds, or last held, each workload's lease: which worker ran it.
  defp workers_of(ids) do
    Repo.all(
      from l in ControlPlane.WorkloadLease,
        join: t in ControlPlane.DeviceToken,
        on: t.id == l.token_id,
        where: l.workload_id in ^ids,
        select: {l.workload_id, t.name}
    )
    |> Map.new()
  end

  defp with_worker(run, workers), do: Map.put(run, :worker, Map.get(workers, run.id))

  # What the ticket needs of a person, as its row on the board says. A ticket with a workload
  # queued is waiting for a worker, and the earlier failure was answered by the approval.
  defp ticket_needs(repository, number, workloads, pull) do
    key = {repository, number}
    latest = List.last(workloads)

    row = %{
      repository: repository,
      number: number,
      settled_at: latest.settled_at,
      waiting: if(latest.state == "queued", do: %{}, else: nil)
    }

    asked =
      for q <- Questions.questions(),
          q.repository == repository and q.ticket == number,
          do: q.question

    needs(row, List.first(asked), Map.get(runs_of([key]), key, []), pull)
  end

  # A workload that spent nothing carries zeros, so a reader never has to test for absence.
  defp with_spend(%Workload{} = w, spends) do
    spend = Map.get_lazy(spends, w.id, fn -> ControlPlane.Spend.figures([], w.state) end)
    w |> WorkloadRead.workload() |> Map.put(:spend, spend)
  end
end
