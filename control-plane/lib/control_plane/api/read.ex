defmodule ControlPlane.Api.Read do
  @moduledoc """
  What the API reads from the database, as maps ready to be written as JSON. Nothing here
  writes. The workload's own document and its record are not passed on whole: a workload is
  shown by what a person looks at, and its steps are read from the record on their own.
  """

  import ControlPlane.WorkloadState, only: [is_failed: 1]
  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{
    Account,
    DeviceTokens,
    Diagnoses,
    Event,
    Finding,
    PullRequests,
    Repo,
    Scheduling,
    WaitingTickets,
    Workload,
    Workloads
  }

  # Where the skills and the releases the executor is built with are kept.
  @athenaeum "https://github.com/erinversfeldcodes/athenaeum"

  @max_page 500

  # The kinds a run's document can ask for, in the order they take precedence; the board's SQL
  # and `kind/1` both read this list.
  @kinds ControlPlane.WorkloadKind.fields()

  @doc "The largest page of events one request may ask for."
  def max_page, do: @max_page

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
  else queued or going, `%{kind: "failure", step: ..., runs: n}` for a ticket whose latest run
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
    asked = for q <- questions(), into: %{}, do: {{q.repository, q.ticket}, q.question}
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
      |> Map.put(:runs, Enum.map(row_runs, &Map.drop(&1, [:settled, :reason])))
      |> Map.put(:spend_usd, Map.get(spent, key, 0.0))
      |> Map.put(:needs, needs(row, asked[key], row_runs, pulls[key]))
      |> Map.put(:held, held[key])
    end)
  end

  # When the pull request merged, as a time a client can read, or nil while it has not.
  defp merged_at(%{merged_at: %DateTime{} = at}), do: utc(at)
  defp merged_at(_), do: nil

  # When each ticket was last approved: a person's approval starts the work and a new one starts
  # it again, so the latest is the one the elapsed time is counted from.
  defp approved_at_of([]), do: %{}

  defp approved_at_of(keys) do
    repositories = keys |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
    numbers = keys |> Enum.map(&elem(&1, 1)) |> Enum.uniq()
    wanted = MapSet.new(keys)

    Repo.all(
      from w in Workload,
        where: w.repository in ^repositories and w.ticket_number in ^numbers,
        group_by: [w.repository, w.ticket_number],
        select:
          {w.repository, w.ticket_number,
           max(fragment("?->'approval'->>'approvedAt'", w.workload))}
    )
    |> Enum.filter(fn {repository, number, _} -> MapSet.member?(wanted, {repository, number}) end)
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
    asked = for q <- questions(), into: %{}, do: {{q.repository, q.ticket}, q.question}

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
        from w in Workload,
          where:
            w.repository in ^repositories and w.ticket_number in ^numbers and
              w.state == "queued" and not review?(w.workload)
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
        unjudged_needs(row, question, runs, pull)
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
    repositories = keys |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
    numbers = keys |> Enum.map(&elem(&1, 1)) |> Enum.uniq()
    wanted = MapSet.new(keys)

    Repo.all(
      from w in Workload,
        where: w.repository in ^repositories and w.ticket_number in ^numbers,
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
    |> Enum.filter(&MapSet.member?(wanted, {&1.repository, &1.number}))
    |> Enum.group_by(&{&1.repository, &1.number}, fn w ->
      %{
        kind: w.kind || "implementation",
        state: w.state,
        lens: w.lens,
        at: utc(w.at),
        verdict: w.verdict,
        settled: w.settled,
        reason: w.reason,
        failed_gate: w.failed_gate
      }
    end)
  end

  defp spent_usd([]), do: %{}

  defp spent_usd(keys) do
    repositories = keys |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
    numbers = keys |> Enum.map(&elem(&1, 1)) |> Enum.uniq()
    wanted = MapSet.new(keys)

    Repo.all(
      from e in ControlPlane.SpendEntry,
        where: e.repository in ^repositories and e.ticket_number in ^numbers and e.unit == "usd",
        group_by: [e.repository, e.ticket_number],
        select: {{e.repository, e.ticket_number}, coalesce(sum(e.amount), 0.0)}
    )
    |> Enum.filter(fn {key, _} -> MapSet.member?(wanted, key) end)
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
    latest =
      from w in Workload,
        where: w.repository in ^watched,
        distinct: [w.repository, w.ticket_number],
        order_by: [w.repository, w.ticket_number, desc: w.inserted_at, desc: w.id],
        select: %{
          id: w.id,
          repository: w.repository,
          number: w.ticket_number,
          state: w.state,
          inserted_at: w.inserted_at,
          title: fragment("?->'ticket'->>'title'", w.workload),
          kind:
            fragment(
              "(select k from unnest(?::text[]) with ordinality as t(k, n) where jsonb_exists(?, k) order by n limit 1)",
              type(^@kinds, {:array, :string}),
              w.workload
            ),
          settled_at: w.settled_at,
          approver: fragment("?->'approval'->>'approvedBy'", w.workload),
          workloads: fragment("count(*) over (partition by ?, ?)", w.repository, w.ticket_number)
        }

    Repo.all(
      from l in subquery(latest),
        order_by: [desc: l.inserted_at, asc: l.repository, asc: l.number],
        limit: ^limit
    )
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
        sort_at: utc(row.inserted_at)
      }
    end)
  end

  # A queued workload is waiting for a worker; whether any executor of its approver is
  # connected is read once for the page, after it is cut.
  defp queued(%{state: "queued", approver: approver, inserted_at: at}),
    do: %{since: utc(at), approved_by: approver, no_worker: :unknown}

  defp queued(_row), do: nil

  # Workloads keep their insert time without a zone; it is UTC.
  defp utc(%NaiveDateTime{} = at), do: DateTime.from_naive!(at, "Etc/UTC")
  defp utc(%DateTime{} = at), do: at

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
          title: get_in(first.workload, ["ticket", "title"]),
          url: get_in(first.workload, ["ticket", "url"]),
          workloads: Enum.map(workloads, &(&1 |> with_spend(spends) |> with_worker(workers))),
          pull_request: pull,
          needs: ticket_needs(repository, number, workloads, pull),
          approved_at: approved_at_of([{repository, number}])[{repository, number}],
          merged_at: merged_at(pull),
          spend: ControlPlane.Spend.ticket(repository, number)
        }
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
      for q <- questions(), q.repository == repository and q.ticket == number, do: q.question

    needs(row, List.first(asked), Map.get(runs_of([key]), key, []), pull)
  end

  # A workload that spent nothing carries zeros, so a reader never has to test for absence.
  defp with_spend(%Workload{} = w, spends) do
    spend = Map.get_lazy(spends, w.id, fn -> ControlPlane.Spend.figures([], w.state) end)
    w |> workload() |> Map.put(:spend, spend)
  end

  @doc "A workload as a person looks at it."
  @spec workload(%Workload{}) :: map()
  def workload(%Workload{} = w) do
    %{
      id: w.id,
      repository: w.repository,
      ticket_number: w.ticket_number,
      kind: kind(w.workload),
      lens: get_in(w.workload || %{}, ["review", "lens"]),
      state: w.state,
      reason: w.reason,
      parent_id: w.parent_id,
      approved_by: get_in(w.workload || %{}, ["approval", "approvedBy"]),
      started_at: w.started_at,
      finished_at: w.finished_at,
      settled_at: w.settled_at,
      created_at: w.inserted_at,
      ticket_sha256: get_in(w.record || %{}, ["ticketSha256"]),
      verdict: get_in(w.record || %{}, ["completeness", "verdict"]),
      provenance: provenance(w),
      agent: agent(w),
      tests: tests(w),
      context_use: context_use(w),
      refused: refused(w),
      action_judgements: ControlPlane.ActionJudgements.of_record(w.record),
      trigger: trigger(w),
      pushed: pushed(w),
      branch: branch(w),
      failed_gate: failed_gate(w),
      did: did(w)
    }
  end

  # What a run did, in a sentence, said from what its record holds. It is never what the agent
  # wrote: that is read from its own route, when a person asks for it.
  defp did(%Workload{state: "cancelled"}), do: "Cancelled."

  defp did(%Workload{state: "failed"} = w) do
    case failed_gate(w) do
      nil -> "Failed."
      gate -> "Stopped at the #{gate} gate."
    end
  end

  defp did(%Workload{state: "blocked", record: %{"question" => question}})
       when is_binary(question) and question != "",
       do: "Stopped to ask a question."

  defp did(%Workload{state: "completed"} = w) do
    record = w.record || %{}

    case kind(w.workload) do
      "review" -> did_review(get_in(w.workload, ["review", "lens"]), record["review"] || %{})
      "revision" -> did_revision(record)
      "completeness" -> did_judged(record["completeness"] || %{})
      "gap" -> "Questioned what the ticket is missing."
      _ -> did_implementation(record)
    end
  end

  defp did(_), do: nil

  defp did_implementation(%{"pullRequest" => %{"number" => number} = pull}) do
    case pull["commit"] do
      commit when is_binary(commit) and commit != "" ->
        "Changed the code, pushed #{short(commit)} and opened pull request ##{number}."

      _ ->
        "Opened pull request ##{number}."
    end
  end

  defp did_implementation(_), do: "Finished without opening a pull request."

  defp did_review(lens, review) do
    findings = List.wrap(review["findings"])
    blocking = Enum.count(findings, &(is_map(&1) and &1["blocking"] == true))
    under = "Read the change under the #{lens} lens"

    case findings do
      [] -> "#{under} and found nothing."
      _ -> "#{under}: #{count(length(findings), "finding")}, #{blocking} #{blocks(blocking)}."
    end
  end

  defp blocks(1), do: "blocks"
  defp blocks(_), do: "block"

  defp did_revision(record) do
    answered = count(length(List.wrap(record["findingAccounts"])), "finding")

    case get_in(record, ["pullRequest", "commit"]) do
      commit when is_binary(commit) and commit != "" ->
        "Answered #{answered} and pushed #{short(commit)}."

      _ ->
        "Answered #{answered}."
    end
  end

  defp did_judged(%{"verdict" => verdict} = judged) when is_binary(verdict) do
    requirements = List.wrap(judged["requirements"])
    met = Enum.count(requirements, &(is_map(&1) and &1["status"] == "met"))

    "Judged the ticket #{String.replace(verdict, "_", " ")}: #{met} of #{count(length(requirements), "requirement")} met."
  end

  defp did_judged(_), do: "Judged the ticket."

  defp short(commit), do: String.slice(commit, 0, 7)
  defp count(1, noun), do: "1 #{noun}"
  defp count(number, noun), do: "#{number} #{noun}s"

  # The first gate that failed or timed out, by name; nil for a run with none.
  defp failed_gate(%Workload{record: %{"gates" => gates}}) when is_list(gates) do
    Enum.find_value(gates, fn
      %{"name" => name, "result" => %{"outcome" => outcome}}
      when is_binary(name) and outcome in ["failed", "timed out", "timed_out"] ->
        name

      _ ->
        nil
    end)
  end

  defp failed_gate(_), do: nil

  # The branch a run pushed, and where the code host shows it; nil for a run that pushed none.
  defp branch(%Workload{repository: repository, record: %{"pushedBranch" => %{"branch" => name}}})
       when is_binary(name) and name != "",
       do: %{name: name, url: "https://github.com/#{repository}/tree/#{name}"}

  defp branch(_), do: nil

  # Why a revision was made: what it was told when it was made. A revision kept before that was
  # recorded is `unknown`, and is not guessed from what it was told to fix. A run that is not a
  # revision has none.
  defp trigger(%Workload{workload: %{"revision" => revision}}) when is_map(revision),
    do: Map.get(revision, "trigger") || %{"kind" => "unknown"}

  defp trigger(_), do: nil

  # The commit a run put on its branch, and where the code host shows it. A run that pushed
  # nothing (a revision of the description only) or whose record was kept before the commit was
  # noted has none.
  defp pushed(%Workload{repository: repository, record: %{"pullRequest" => %{"commit" => sha}}})
       when is_binary(sha) and sha != "",
       do: %{sha: sha, url: "https://github.com/#{repository}/commit/#{sha}"}

  defp pushed(_), do: nil

  # What the run's red-first check found: how many tests it proved, which it flags and whether
  # code with tests to run was left without one.
  defp tests(%Workload{record: record}) do
    proofs = List.wrap((record || %{})["proofs"])

    %{
      proven: Enum.count(proofs, &(&1["verdict"] == "VERDICT_PROVEN")),
      flagged: for(p <- proofs, p["verdict"] != "VERDICT_PROVEN", do: p["path"]),
      untested: (record || %{})["untested"] == true
    }
  end

  # How large the agent's context grew, how often the runtime compacted it and how the cache served
  # it, as the record says. A record that has none is nil, and a figure the message leaves out is
  # nil too (the share) or zero (a count the runtime reported none of), never filled in. The
  # executor writes 64-bit counts as strings, so they are read back as numbers.
  defp context_use(%Workload{record: %{"contextUse" => %{} = used}}) do
    %{
      requests: whole(used["requests"]),
      peak_input_tokens: whole(used["peakInputTokens"]),
      input_tokens: whole(used["inputTokens"]),
      cache_creation_tokens: whole(used["cacheCreationTokens"]),
      cache_read_tokens: whole(used["cacheReadTokens"]),
      cache_read_share: used["cacheReadShare"],
      compactions: whole(used["compactions"])
    }
  end

  defp context_use(_), do: nil

  # What the run asked for and the guardrails refused, as the executor wrote it: the layer, what
  # was asked, and the rule. A record with none, or no record, is an empty list.
  defp refused(%Workload{record: %{"refused" => [_ | _] = refused}}) do
    for %{} = r <- refused, do: %{layer: r["layer"], what: r["what"], why: r["why"]}
  end

  defp refused(_), do: []

  defp whole(count) when is_integer(count), do: count

  defp whole(count) when is_binary(count) do
    case Integer.parse(count) do
      {number, ""} -> number
      _ -> 0
    end
  end

  defp whole(_), do: 0

  # What ran a workload's agent: what it was asked to use, apart from what answered it. What a
  # record does not say is nil, not what was asked for.
  defp agent(%Workload{} = w) do
    record = w.record || %{}

    %{
      runtime: ControlPlane.Ledger.runtime(w.workload),
      model_given: blank(get_in(w.workload || %{}, ["runtime", "model"])),
      models_answered: answered(record["modelsAnswered"]),
      configuration_sha256: blank(record["configurationSha256"])
    }
  end

  defp answered([_ | _] = models), do: models
  defp answered(_), do: nil

  @doc """
  What ran a workload: the control plane that made it and the executor that ran it. A part the
  workload was kept without is `%{known: false}`; it is never filled in from what is set today,
  because a run can only be compared with another by what it ran under.
  """
  @spec provenance(%Workload{}) :: map()
  def provenance(%Workload{} = w) do
    %{control_plane: control_plane(w.provenance), executor: executor(w.repository, w.record)}
  end

  defp control_plane(%{"controlPlaneCommit" => commit} = kept) do
    %{
      known: true,
      commit: commit,
      commit_time: blank(kept["controlPlaneCommitTime"]),
      athenaeum_ref: kept["athenaeumRef"]
    }
  end

  defp control_plane(%{} = kept) when map_size(kept) > 0,
    do: %{known: true, commit: nil, commit_time: nil, athenaeum_ref: kept["athenaeumRef"]}

  defp control_plane(_), do: %{known: false}

  defp executor(_repository, %{"provenance" => %{} = kept} = record) do
    tag = blank(kept["athenaeumTag"])

    %{
      known: true,
      athenaeum_tag: tag,
      athenaeum_commit: blank(kept["athenaeumCommit"]),
      commit: blank(kept["executorCommit"]),
      commit_time: blank(kept["executorCommitTime"]),
      skills: kept["skills"] || [],
      lenses: kept["lenses"] || [],
      release_url: tag && "#{@athenaeum}/releases/tag/#{tag}",
      skill_files:
        skill_files(record["skills"], tag, ControlPlane.SkillJudgements.of_record(record))
    }
  end

  defp executor(_repository, _record), do: %{known: false}

  # The skills the run loaded, each with its hash, how the agent came to have it, and where its
  # text is at the release the run was built with (nil when the release is not known).
  defp skill_files(skills, tag, judged) when is_list(skills) do
    for %{"name" => name} = skill <- skills do
      %{
        name: name,
        sha256: blank(skill["sha256"]),
        use:
          skill["use"]
          |> to_string()
          |> String.replace_prefix("USE_", "")
          |> String.downcase()
          |> blank(),
        url:
          tag && "#{@athenaeum}/blob/#{tag}/#{blank(skill["path"]) || "skills/#{name}/SKILL.md"}",
        # What one short call of the runtime judged of whether the run followed the skill, a
        # reading of a summary to be checked and not a fact; nil where the run was not judged.
        judgement: judged[name]
      }
    end
  end

  defp skill_files(_, _, _), do: []

  defp blank(""), do: nil
  defp blank(value), do: value

  @doc """
  The gates a workload ran, each with its name and what it came to: its outcome, why it did not
  run, the check it was left to, how long it took and its exit code, and the last lines it
  printed (at most 40) with how many lines came before them. The output can carry private paths,
  so this is read only behind the login. A record that holds more than 40 lines is cut again here.
  """
  @spec gates(%Workload{}) :: [map()]
  def gates(%Workload{record: %{"gates" => gates}}) when is_list(gates) do
    for %{"name" => name} = gate <- gates do
      result = if is_map(gate["result"]), do: gate["result"], else: %{}

      %{
        name: name,
        outcome: result["outcome"],
        reason: result["reason"],
        ci_check: result["ci_check"],
        duration_ms: result["duration_ms"],
        exit_code: result["exit_code"]
      }
      |> Map.merge(output(gate))
    end
  end

  def gates(%Workload{}), do: []

  @output_lines 40

  # The last lines a gate printed, and how many lines were left out: those the executor left out
  # and any this cuts.
  defp output(gate) do
    text = if is_binary(gate["output"]), do: gate["output"], else: ""

    left_out =
      if is_integer(gate["omittedLines"]) and gate["omittedLines"] > 0,
        do: gate["omittedLines"],
        else: 0

    lines = String.split(text, "\n")
    cut = max(length(lines) - @output_lines, 0)

    %{
      output: lines |> Enum.drop(cut) |> Enum.join("\n"),
      omitted_lines: left_out + cut
    }
  end

  @doc """
  Every completeness verdict a ticket has had, oldest first. Each is the verdict as it passed
  the contract, with its requirements and the evidence for each, and when it was given. What
  an evaluation wrote is agent text, which is why this is read only behind the login.
  """
  @spec verdicts(String.t(), integer()) :: [map()]
  def verdicts(repository, number) do
    given =
      Repo.all(
        from w in Workload,
          where:
            w.repository == ^repository and w.ticket_number == ^number and w.state == "completed" and
              not is_nil(fragment("?->'completeness'", w.record)),
          order_by: [asc: w.inserted_at, asc: w.id],
          select: %{
            workload: w.id,
            at: coalesce(w.finished_at, w.inserted_at),
            verdict: fragment("?->'completeness'", w.record),
            trigger: fragment("?->'completeness'->'trigger'", w.workload)
          }
      )

    given
    |> Enum.zip([nil | given])
    |> Enum.map(fn {now, before} ->
      %{
        workload: now.workload,
        at: now.at,
        verdict: now.verdict,
        trigger: now.trigger || %{"kind" => "unknown"},
        changes: before && changes(before.verdict, now.verdict)
      }
    end)
  end

  # What changed in each requirement since the verdict before, matched by their text: met, not
  # met, new or gone.
  defp changes(before, now) do
    was = Map.new(List.wrap(before["requirements"]), &{&1["text"], &1["status"] == "met"})
    is = Map.new(List.wrap(now["requirements"]), &{&1["text"], &1["status"] == "met"})

    for {text, met} <- is do
      %{
        text: text,
        change:
          case Map.fetch(was, text) do
            :error -> "new"
            {:ok, false} -> if met, do: "newly_met", else: "unchanged_unmet"
            {:ok, true} -> if met, do: "unchanged_met", else: "newly_unmet"
          end
      }
    end ++ for({text, _} <- was, not Map.has_key?(is, text), do: %{text: text, change: "removed"})
  end

  @doc """
  How much reviewing a ticket needed: the rounds its runs read their own change in before
  pushing, the reviews and revisions after, and for each lens the findings it made. A finding
  is still there when the newest review under its lens, which is the one that read the latest
  commit, makes it again, and is resolved when an earlier review made it and that one does not.
  A finding is the same finding when its title and where it is are the same.

  Rounds are the reviews under a lens, counted from 1 in the order they were made. A finding
  carries the round that first raised it, every round that made it, the round that fixed it
  (the first review after its last appearance, or nil while it is still there), and the URL of
  the comment that review was posted as (nil when it was not posted). What the record does not
  have is nil.
  """
  @spec review_effort(String.t(), integer()) :: map()
  def review_effort(repository, number) do
    workloads =
      Workloads.for_ticket(repository, number,
        workload: ["review"],
        present: ["completeness", "gap", "revision"],
        record: ["steps", "review"]
      )

    steps =
      for %Workload{record: %{"steps" => steps}} <- workloads,
          step when is_map(step) <- steps,
          do: step

    reviewed =
      for %Workload{
            state: "completed",
            workload: %{"review" => %{"lens" => lens}},
            record: %{"review" => %{} = review}
          } = workload <- workloads,
          is_binary(lens),
          # A review that found nothing writes no findings at all; it is still a round.
          do:
            {lens,
             %{
               findings: for(%{} = f <- List.wrap(review["findings"]), do: f),
               url: workload.report_url
             }}

    lenses =
      reviewed
      |> Enum.group_by(&elem(&1, 0), &elem(&1, 1))
      |> Enum.map(fn {lens, rounds} -> lens_effort(lens, rounds) end)
      |> Enum.sort_by(& &1.lens)

    %{
      local_rounds:
        steps
        |> Enum.filter(&(&1["kind"] in ["STEP_KIND_REVIEW", "KIND_REVIEW"]))
        |> Enum.map(&(&1["round"] || 0))
        |> Enum.uniq()
        |> length(),
      reviews: Enum.count(workloads, &(kind(&1.workload) == "review")),
      revisions: Enum.count(workloads, &(kind(&1.workload) == "revision")),
      lenses: lenses
    }
  end

  defp lens_effort(lens, rounds) do
    key = fn finding -> {finding["title"], finding["location"]} end
    numbered = rounds |> Enum.with_index(1) |> Enum.map(fn {round, n} -> {n, round} end)
    last = length(rounds)

    found =
      numbered
      |> Enum.flat_map(fn {n, round} -> Enum.map(round.findings, &{n, round, &1}) end)
      |> Enum.group_by(fn {_, _, finding} -> key.(finding) end)
      |> Enum.map(fn {_key, [{raised, round, finding} | _] = seen} ->
        appeared = seen |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
        latest = List.last(appeared)

        %{
          order: {raised, Enum.find_index(round.findings, &(key.(&1) == key.(finding)))},
          title: finding["title"],
          severity: finding["severity"],
          blocking: finding["blocking"] == true,
          state: if(latest == last, do: "remaining", else: "resolved"),
          location: Finding.place(finding["location"]),
          evidence: text(finding["evidence"]),
          revision: text(finding["revision"]),
          raised_round: raised,
          rounds: appeared,
          fixed_round: if(latest == last, do: nil, else: latest + 1),
          comment_url: round.url
        }
      end)
      |> Enum.sort_by(& &1.order)
      |> Enum.map(&Map.delete(&1, :order))

    %{
      lens: lens,
      reviews: length(rounds),
      found: length(found),
      resolved: Enum.count(found, &(&1.state == "resolved")),
      remaining: Enum.count(found, &(&1.state == "remaining")),
      findings: found
    }
  end

  defp text(value) when is_binary(value) and value != "", do: value
  defp text(_), do: nil

  @doc "What kind of run a workload's document asks for."
  @spec kind(map() | nil) :: String.t()
  def kind(document), do: ControlPlane.WorkloadKind.of(document)

  @doc """
  A page of a workload's events after a sequence number, in order, with the cursor to ask for
  the next page (`nil` when this one was not full).
  """
  @spec events(Ecto.UUID.t(), non_neg_integer(), pos_integer()) :: %{
          events: [map()],
          next: integer() | nil
        }
  def events(workload_id, after_sequence, limit) do
    events = events_after(workload_id, after_sequence, limit)

    next = if length(events) == limit, do: List.last(events).sequence

    %{events: Enum.map(events, &event/1), next: next}
  end

  @doc "The events after a sequence number, up to a limit, as the schema rows."
  @spec events_after(Ecto.UUID.t(), non_neg_integer(), pos_integer()) :: [%Event{}]
  def events_after(workload_id, after_sequence, limit) do
    Repo.all(
      from e in Event,
        where: e.workload_id == ^workload_id and e.sequence > ^after_sequence,
        order_by: e.sequence,
        limit: ^limit
    )
  end

  @doc "An event as the API writes it."
  @spec event(%Event{}) :: map()
  def event(%Event{} = e),
    do: %{sequence: e.sequence, time: e.time, kind: e.kind, event: e.event}

  @doc """
  What an agent wrote in a run, which is read only behind the login: its last message as its
  account; for a run that stopped to ask, its question; for a run that was diagnosed, what
  stopped it; and for a revision, what it says of each finding. All are cleaned of terminal
  escapes and are otherwise what the executor sent, whose redaction of the secrets it holds has
  already been applied. The first three are nil, and the findings empty, when there is none.
  """
  @spec agent_text(%Workload{}) :: map()
  def agent_text(%Workload{} = w) do
    record = w.record || %{}

    %{
      workload: w.id,
      account: Account.last_message(w.id),
      question: written(record["question"]),
      diagnosis: written(Diagnoses.said(w)),
      findings: Enum.map(List.wrap(record["findingAccounts"]), &finding/1)
    }
  end

  defp finding(account) do
    Map.new(~w(finding changed evidence cannot)a, fn field ->
      {field, written(account[Atom.to_string(field)]) || ""}
    end)
  end

  defp written(text) when is_binary(text) and text != "",
    do: text |> Account.clean() |> String.trim()

  defp written(_), do: nil

  @doc "The steps a workload's record lists, or none."
  @spec steps(%Workload{}) :: [map()]
  def steps(%Workload{record: %{"steps" => steps}}) when is_list(steps), do: steps
  def steps(%Workload{}), do: []

  @doc """
  The questions waiting for a person: workloads that ended blocked with a question, for a ticket
  that has had no workload since (a later workload is what an answer starts).
  """
  @spec questions() :: [map()]
  def questions do
    waiting =
      Repo.all(
        from w in Workload,
          as: :asked,
          where: w.state == "blocked",
          where: fragment("coalesce(?->>'question', '') <> ''", w.record),
          where:
            not exists(
              from l in Workload,
                where:
                  l.repository == parent_as(:asked).repository and
                    l.ticket_number == parent_as(:asked).ticket_number and
                    l.inserted_at > parent_as(:asked).inserted_at,
                select: 1
            ),
          order_by: [desc: w.finished_at, desc: w.inserted_at, desc: w.id]
      )

    answers =
      ControlPlane.Answers.for_tickets(Enum.map(waiting, &{&1.repository, &1.ticket_number}))

    Enum.map(waiting, fn w ->
      asked = split_question(w.record["question"])

      %{
        workload: w.id,
        question: asked.question,
        about: asked.about,
        recommended: asked.recommended,
        repository: w.repository,
        ticket: w.ticket_number,
        title: get_in(w.workload, ["ticket", "title"]),
        asked_at: w.finished_at,
        earlier_answer:
          ControlPlane.Answers.earlier(
            Map.get(answers, {w.repository, w.ticket_number}, []),
            w.record["question"]
          )
      }
    end)
  end

  # What an agent wrote as its question: the question, then optionally the requirement it is about
  # (a line `About:`) and the answer it would choose (a line `Recommended answer:`, which runs to
  # the end). A question that has neither is served as written.
  defp split_question(text) when is_binary(text) do
    lines = String.split(text, "\n")

    {before, recommended} =
      case Enum.split_while(lines, &(not String.starts_with?(&1, "Recommended answer:"))) do
        {before, [first | rest]} ->
          answer = String.trim_leading(String.replace_prefix(first, "Recommended answer:", ""))
          {before, String.trim(Enum.join([answer | rest], "\n"))}

        {before, []} ->
          {before, nil}
      end

    {about, question} = Enum.split_with(before, &String.starts_with?(&1, "About:"))

    %{
      question: question |> Enum.join("\n") |> String.trim(),
      about:
        case about do
          [line | _] -> line |> String.replace_prefix("About:", "") |> String.trim() |> blank()
          [] -> nil
        end,
      recommended: if(recommended in [nil, ""], do: nil, else: recommended)
    }
  end

  defp split_question(other), do: %{question: other, about: nil, recommended: nil}
end
