defmodule ControlPlane.Workloads do
  @moduledoc "Creating and reading workloads."

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  require Logger

  alias ControlPlane.{Repo, Workload, WorkloadView, Clock}

  @doc """
  Keep a workload, given as the contract's JSON mapping, queued.

  It must be a workload: an id that is a UUID, a repository with an owner and a
  name, and a ticket with a number (a number the mapping writes as a string).
  """
  @spec create(map(), keyword()) ::
          {:ok, %Workload{}} | {:error, :not_a_workload | :already_exists}
  def create(workload, options \\ [])

  def create(
        %{"id" => id, "repository" => %{"owner" => owner, "name" => name}} = workload,
        options
      )
      when is_binary(owner) and is_binary(name) do
    workload = ControlPlane.Reach.add(workload, "#{owner}/#{name}")
    workload = ControlPlane.SkillJudgements.ask(workload, "#{owner}/#{name}")
    workload = ControlPlane.ActionJudgements.ask(workload, "#{owner}/#{name}")

    workload =
      ControlPlane.ActionJudgements.gate(workload, "#{owner}/#{name}", options[:athenaeum_ref])

    with {:ok, id} <- Ecto.UUID.cast(id),
         {:ok, number} <- ticket_number(workload) do
      made = %Workload{
        id: id,
        repository: "#{owner}/#{name}",
        ticket_number: number,
        state: "queued",
        workload: workload,
        parent_id: options[:parent],
        budget_base: options[:budget_base] || 0,
        provenance: provenance(options),
        inserted_at: DateTime.utc_now()
      }

      # Due from the moment it is made: a run is never queued with no time it is due.
      %{made | due_at: ControlPlane.Scheduling.due_of(made)}
      |> Ecto.Changeset.change()
      |> Ecto.Changeset.unique_constraint(:id, name: :workloads_pkey)
      |> Repo.insert()
      |> case do
        {:ok, record} -> {:ok, woken(record)}
        {:error, _changeset} -> {:error, :already_exists}
      end
    else
      _ -> {:error, :not_a_workload}
    end
  end

  def create(_, _options), do: {:error, :not_a_workload}

  # A claim woken inside this transaction would not see the row yet; it looks again soon.
  defp woken(record) do
    if ControlPlane.Scheduling.pull_request_work?(record.workload),
      do: ControlPlane.ClaimWakeups.notify()

    record
  end

  # What the control plane ran under when it made the workload, kept on it: the commit its image
  # was built from, and the Athenaeum release it read when it read one for the workload. Both are
  # taken as the workload is made, so changing the setting later does not change them.
  defp provenance(options) do
    %{
      "controlPlaneCommit" => build_commit(),
      "controlPlaneCommitTime" => Application.get_env(:control_plane, :build_commit_time),
      "athenaeumRef" => options[:athenaeum_ref],
      "ticketReadAt" => iso(options[:ticket_read_at] || DateTime.utc_now()),
      "editToldAt" => options[:edit_told_at] && iso(options[:edit_told_at])
    }
  end

  defp iso(%DateTime{} = time), do: DateTime.to_iso8601(time)

  @doc """
  When the ticket text a workload carries was read, so an edit made after it is one the
  workload has not been given. A workload made before the time was kept was read when it was
  made.
  """
  @spec ticket_read_at(%Workload{}) :: DateTime.t()
  def ticket_read_at(%Workload{} = workload),
    do: provenance_time(workload, "ticketReadAt") || workload.inserted_at

  @doc "The latest edit the ticket was told the workload did not use, or nil when it was told none."
  @spec edit_told_at(%Workload{}) :: DateTime.t() | nil
  def edit_told_at(%Workload{} = workload), do: provenance_time(workload, "editToldAt")

  defp provenance_time(workload, key) do
    with text when is_binary(text) <- (workload.provenance || %{})[key],
         {:ok, time, _} <- DateTime.from_iso8601(text) do
      time
    else
      _ -> nil
    end
  end

  @doc "The commit the running control plane was built from, or nil when the build did not say."
  @spec build_commit() :: String.t() | nil
  def build_commit do
    case Application.get_env(:control_plane, :build_commit) do
      commit when is_binary(commit) and commit != "" -> commit
      _ -> nil
    end
  end

  @doc """
  The workload of a ticket whose pull request is the one to look at: the latest that
  completed with a pull request in its record, which is not a review. Latest is by revision
  attempt, since workloads made in the same second cannot be told apart by when.
  """
  @spec pull_request_workload(String.t(), integer()) :: %Workload{} | nil
  def pull_request_workload(repository, number) do
    # A ticket started again has left what it had behind, however far that was revised.
    restart = restarts(repository, number)

    Repo.one(
      from w in Workload,
        where:
          w.repository == ^repository and w.ticket_number == ^number and w.state == "completed" and
            fragment("COALESCE((?->>'restart')::int, 0) = ?", w.workload, ^restart) and
            not review?(w.workload) and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        order_by: [
          desc: fragment("COALESCE((?->'revision'->>'attempt')::int, 0)", w.workload),
          desc: w.inserted_at,
          desc: w.id
        ],
        limit: 1
    )
  end

  @doc """
  Resume a workload's pull request: it is unsettled again, so settling looks at the pull
  request as it is now, and the revisions it may have are counted from the attempt it had
  reached. `approval_at` is the approval this was done for, and `ticket` the ticket as it reads
  at that approval: the revisions and reviews that follow are given it, not the text stored at
  the first run.
  """
  @spec resume(%Workload{}, DateTime.t(), map()) :: :ok
  def resume(%Workload{} = workload, approval_at, ticket) when is_map(ticket) do
    provenance =
      Map.merge(workload.provenance || %{}, %{
        "ticketReadAt" => iso(DateTime.utc_now()),
        "editToldAt" => nil
      })

    Repo.update_all(from(w in Workload, where: w.id == ^workload.id),
      set: [
        workload: Map.put(workload.workload, "ticket", ticket),
        provenance: provenance,
        settled_at: nil,
        resumed_for: approval_at,
        budget_base: WorkloadView.attempt(workload),
        updated_at: DateTime.utc_now()
      ]
    )

    :ok
  end

  @doc "The number of a workload's pull request, from the address its record holds."
  @spec pull_request_number(%Workload{}) :: {:ok, String.t()} | {:error, String.t()}
  def pull_request_number(%Workload{} = workload),
    do: pull_request_number(workload.repository, WorkloadView.pull_request_url(workload))

  @doc """
  `pull_request_number/1` for a pull request address read on its own, so a caller that selects
  only that address from the record need not load the whole record to find the number.
  """
  @spec pull_request_number(String.t(), String.t() | nil) ::
          {:ok, String.t()} | {:error, String.t()}
  def pull_request_number(repository, url) do
    url = url || ""

    case Regex.run(~r{^https://github\.com/([^/]+/[^/]+)/pull/(\d+)$}, url) do
      [_, ^repository, number] -> {:ok, number}
      _ -> {:error, "the pull request #{inspect(url)} is not one of #{repository}"}
    end
  end

  @doc """
  The branch the executor recorded when it opened the workload's pull request, or `nil` when
  the record holds none (a pull request opened before the branch was recorded).
  """
  @spec recorded_branch(%Workload{}) :: String.t() | nil
  def recorded_branch(%Workload{} = workload) do
    case WorkloadView.pull_request_branch(workload) do
      branch when is_binary(branch) and branch != "" -> branch
      _ -> nil
    end
  end

  @legacy_prefix "heph/"

  @doc """
  Whether a change whose head is `head_ref` is the one this workload opened. The runtime's
  own change is the one whose head is the branch the executor recorded, whatever the branch
  is called: a person's change under a similar name is not it. A workload whose record holds
  no branch (opened before one was recorded) falls back on the name the runtime always gave
  then, which began `heph/`.
  """
  @spec runtime_branch?(%Workload{}, String.t() | nil) :: boolean()
  def runtime_branch?(%Workload{} = workload, head_ref) do
    head_ref = head_ref || ""

    case recorded_branch(workload) do
      nil -> String.starts_with?(head_ref, @legacy_prefix)
      recorded -> head_ref == recorded
    end
  end

  @doc """
  The settled workloads, in any repository, that opened a pull request, settled since the
  given time, the latest for each ticket.
  """
  @spec settled_pull_requests(DateTime.t(), :all | keyword()) :: [%Workload{}]
  def settled_pull_requests(since, parts \\ :all) do
    repositories =
      Repo.all(
        from w in Workload,
          where: not is_nil(w.settled_at) and w.updated_at >= ^since,
          distinct: true,
          select: w.repository
      )

    settled_with_pull_request(repositories, since, parts)
  end

  @doc "Make a settled workload awaiting settlement again, so it is looked at on the next pass."
  @spec unsettle(String.t()) :: :ok
  def unsettle(id) do
    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [settled_at: nil, updated_at: DateTime.utc_now()]
    )

    :ok
  end

  @doc """
  The settled workloads of these repositories that opened a pull request, settled since the
  given time, the latest for each ticket. A pull request that is merged after its ticket was
  settled is only seen by looking at these again.
  """
  @spec settled_with_pull_request([String.t()], DateTime.t(), :all | keyword()) :: [%Workload{}]
  def settled_with_pull_request(repositories, since, parts \\ :all) do
    query =
      from w in Workload,
        where:
          w.repository in ^repositories and not is_nil(w.settled_at) and w.updated_at >= ^since and
            change_run?(w.workload) and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        order_by: [w.inserted_at, w.id]

    query
    |> select_parts(parts)
    |> Repo.all()
    |> Enum.group_by(&{&1.repository, &1.ticket_number})
    |> Enum.map(fn {_ticket, workloads} -> List.last(workloads) end)
  end

  @doc """
  Who approved the ticket, and when, as the last run built on an approval says: `{:ok, %{login,
  text}}`, or `{:skip, :no_approval}` when none of the ticket's runs carries one. Of several
  tickets the last approval of any is the one.
  """
  @spec latest_approval(String.t(), [integer()]) ::
          {:ok, %{login: String.t(), text: String.t()}} | {:skip, :no_approval}
  def latest_approval(repository, numbers) do
    numbers
    |> Enum.flat_map(&for_ticket(repository, &1, workload: ["approval"]))
    |> Enum.filter(&match?(%{"approval" => %{"approvedBy" => _}}, &1.workload))
    |> List.last()
    |> case do
      %Workload{workload: %{"approval" => approval}} ->
        {:ok, %{login: approval["approvedBy"], text: approval["approvedAt"]}}

      nil ->
        {:skip, :no_approval}
    end
  end

  @doc "The login a request says approved it, or nil where it carries no approval."
  @spec approver(map() | nil) :: String.t() | nil
  def approver(%{"approval" => %{"approvedBy" => login}}) when is_binary(login) and login != "",
    do: login

  def approver(_request), do: nil

  @doc """
  The approver of the ticket's implementing workload as it stood when `workload` was made: the
  last run of the ticket made before it that is neither a revision, a review, an evaluation nor
  a gap and carries an approval. Nil where there is none.
  """
  @spec implementing_approver(%Workload{}) :: String.t() | nil
  def implementing_approver(%Workload{} = workload) do
    kinds = ControlPlane.WorkloadKind.fields()

    from(w in Workload,
      where:
        w.repository == ^workload.repository and w.ticket_number == ^workload.ticket_number and
          w.id != ^workload.id and w.inserted_at <= ^workload.inserted_at,
      where: fragment("NOT jsonb_exists_any(?, ?)", w.workload, ^kinds),
      where: fragment("?->'approval'->>'approvedBy' IS NOT NULL", w.workload),
      order_by: [desc: w.inserted_at, desc: w.id],
      limit: 1,
      select: fragment("?->'approval'->>'approvedBy'", w.workload)
    )
    |> Repo.one()
  end

  @doc """
  The runs of a repository that made findings, before a push or in a review, oldest first, with
  the parts of their documents asked for.
  """
  @spec with_findings(String.t(), :all | keyword()) :: [%Workload{}]
  def with_findings(repository, parts) do
    from(w in Workload,
      where:
        w.repository == ^repository and not repeat?(w.provenance) and
          (fragment("?->'prepushFindings' IS NOT NULL", w.record) or
             review?(w.workload)),
      order_by: [asc: w.inserted_at, asc: w.id]
    )
    |> select_parts(parts)
    |> Repo.all()
  end

  @doc "Every completeness evaluation of these repositories, oldest first."
  @spec evaluations([String.t()], :all | keyword()) :: [%Workload{}]
  def evaluations(repositories, parts \\ :all) do
    query =
      from w in Workload,
        where:
          w.repository in ^repositories and not repeat?(w.provenance) and
            completeness?(w.workload),
        order_by: [w.inserted_at, w.started_at, w.id]

    query |> select_parts(parts) |> Repo.all()
  end

  @doc "Every step of the questioning of these repositories' tickets, oldest first."
  @spec steps([String.t()], :all | keyword()) :: [%Workload{}]
  def steps(repositories, parts \\ :all) do
    query =
      from w in Workload,
        where: w.repository in ^repositories and gap?(w.workload),
        order_by: [w.inserted_at, w.started_at, w.id]

    query |> select_parts(parts) |> Repo.all()
  end

  @doc """
  Restrict a query of anything that has a `repository` and a `ticket_number` (workloads, the
  spend ledger) to exactly these tickets, `[{repository, number}]`. Matching the pairs in the
  database, and not the repositories and the numbers each, is what stops a query returning every
  repository's ticket 7 when one repository's was asked for.
  """
  @spec for_tickets(Ecto.Queryable.t(), [{String.t(), integer()}]) :: Ecto.Query.t()
  def for_tickets(query, tickets) do
    repositories = Enum.map(tickets, &elem(&1, 0))
    numbers = Enum.map(tickets, &elem(&1, 1))

    from r in query,
      where:
        fragment(
          "(?, ?) IN (SELECT t.repository, t.number FROM unnest(?::text[], ?::bigint[]) AS t(repository, number))",
          r.repository,
          r.ticket_number,
          type(^repositories, {:array, :string}),
          type(^numbers, {:array, :integer})
        )
  end

  @doc "The runs that started in `[from, to)`."
  @spec started_between(DateTime.t(), DateTime.t()) :: Ecto.Query.t()
  def started_between(from, to) do
    from w in Workload,
      where: not is_nil(w.started_at) and w.started_at >= ^from and w.started_at < ^to
  end

  @doc """
  The first run of each ticket that made a change, with when it was queued, when the ticket
  closed and the number of the pull request its runs named: what a ticket's life is measured
  from. A revision, a review and a judgement do not begin a ticket's life.
  """
  @spec first_change_runs() :: Ecto.Query.t()
  def first_change_runs do
    from w in Workload,
      where: change_run?(w.workload) and not revision?(w.workload),
      group_by: [w.repository, w.ticket_number],
      select: %{
        repository: w.repository,
        ticket: w.ticket_number,
        approved: min(w.inserted_at),
        closed: max(w.ticket_closed_at),
        pr: max(pr_number(w.record))
      }
  end

  @doc """
  How many runs were claimed in `[from, to)` and the mean seconds they waited from being queued to
  being claimed (a wait that would be negative counts as none), or `nil` where none were.
  """
  @spec wait_between(DateTime.t(), DateTime.t()) :: %{
          count: non_neg_integer(),
          mean_seconds: float() | nil
        }
  def wait_between(from, to) do
    {count, mean} =
      Repo.one(
        from w in Workload,
          where: not is_nil(w.claimed_at) and w.claimed_at >= ^from and w.claimed_at < ^to,
          select:
            {count(w.id),
             avg(fragment("greatest(extract(epoch from ? - ?), 0)", w.claimed_at, w.inserted_at))}
      )

    %{count: count, mean_seconds: mean && Decimal.to_float(mean)}
  end

  @doc """
  How many queued runs with no lease have waited since `since` or before, for each person who
  approved them (by login, in lower case).
  """
  @spec waiting_by_approver(DateTime.t()) :: [{String.t() | nil, non_neg_integer()}]
  def waiting_by_approver(since) do
    Repo.all(
      from w in Workload,
        left_join: l in ControlPlane.WorkloadLease,
        on: l.workload_id == w.id and l.active,
        where: w.state == "queued" and is_nil(l.workload_id) and w.inserted_at <= ^since,
        group_by: fragment("lower(?->'approval'->>'approvedBy')", w.workload),
        select: {fragment("lower(?->'approval'->>'approvedBy')", w.workload), count(w.id)}
    )
  end

  @doc "The tickets whose branch was pushed at or before `since` and has no pull request yet."
  @spec unopened_since(DateTime.t()) :: [{String.t(), integer()}]
  def unopened_since(since) do
    Repo.all(
      from w in Workload,
        where: w.state in ["pushed", "opening"] and w.finished_at <= ^since,
        order_by: [w.finished_at, w.id],
        select: {w.repository, w.ticket_number}
    )
  end

  @doc """
  The workloads of a ticket, oldest first. Workloads made in the same instant are ordered by id,
  so the order is the same on every call rather than whatever the database happens to return.
  """
  @spec for_ticket(String.t(), integer(), :all | keyword()) :: [%Workload{}]
  def for_ticket(repository, number, parts \\ :all) do
    query =
      from w in Workload,
        where: w.repository == ^repository and w.ticket_number == ^number,
        order_by: [w.inserted_at, w.id]

    query |> select_parts(parts) |> Repo.all()
  end

  @doc """
  The workloads made in a window, oldest first, a page at a time: those made from `from` up to
  but not including `to`, and after `position` (a made-at time and an id) where one is given,
  which is itself included when `inclusive` is true. Ordered by made-at time and id, so that
  going on from the last one seen reads each workload once.
  """
  @spec between(
          DateTime.t(),
          DateTime.t(),
          {DateTime.t(), Ecto.UUID.t()} | nil,
          boolean(),
          pos_integer(),
          parts()
        ) :: [%Workload{}]
  def between(from, to, position, inclusive, limit, parts) do
    query =
      from w in Workload,
        where: w.inserted_at >= ^from and w.inserted_at < ^to,
        order_by: [w.inserted_at, w.id],
        limit: ^limit

    query
    |> after_position(position, inclusive)
    |> select_parts(parts)
    |> Repo.all()
  end

  defp after_position(query, nil, _inclusive), do: query

  defp after_position(query, {at, id}, true) do
    from w in query,
      where: fragment("(?, ?) >= (?, ?)", w.inserted_at, w.id, ^at, type(^id, :binary_id))
  end

  defp after_position(query, {at, id}, false) do
    from w in query,
      where: fragment("(?, ?) > (?, ?)", w.inserted_at, w.id, ^at, type(^id, :binary_id))
  end

  # Choose which parts of the two documents a listing selects. The documents are large and a pass
  # reads many workloads, so each call names what it reads: `:all`, or `workload:`, `present:`
  # and `record:`, each a list of top-level keys. A `present:` key of the workload is kept as an
  # empty map, to say that it is there without its text. What is not named is an empty map.
  @type parts :: :all | [workload: [String.t()], present: [String.t()], record: [String.t()]]

  defp select_parts(query, :all), do: query

  defp select_parts(query, parts) do
    names = Keyword.get(parts, :workload, [])
    present = Keyword.get(parts, :present, [])
    record = Keyword.get(parts, :record, [])

    # Every column but the two documents is named, so that they are not returned and then
    # replaced: what a select_merge adds to a query with no select of its own is the whole row.
    columns = Workload.__schema__(:fields) -- [:workload, :record]

    from(w in exclude(query, :select),
      select: struct(w, ^columns),
      select_merge: %{
        workload:
          type(
            fragment(
              "coalesce((select jsonb_object_agg(e.key, case when e.key = any(?) then '{}'::jsonb else e.value end) from jsonb_each(?) e where e.key = any(?) or e.key = any(?)), '{}'::jsonb)",
              ^present,
              w.workload,
              ^names,
              ^present
            ),
            :map
          ),
        record:
          type(
            fragment(
              "coalesce((select jsonb_object_agg(e.key, e.value) from jsonb_each(?) e where e.key = any(?)), '{}'::jsonb)",
              w.record,
              ^record
            ),
            :map
          )
      }
    )
  end

  @doc """
  The newest of these listed workloads in full, or nil when it has gone since it was listed: a
  pass reading many must not stop for one that was deleted meanwhile.
  """
  @spec newest_in_full([%Workload{}]) :: %Workload{} | nil
  def newest_in_full(workloads),
    do: workloads |> List.last() |> List.wrap() |> in_full() |> List.first()

  @doc """
  Two weeks before this time: how far back a settled pull request is still looked at, to see that
  its base has moved on, that it was judged, or that a webhook names it.
  """
  @spec fortnight_before(DateTime.t()) :: DateTime.t()
  def fortnight_before(time), do: Clock.days_ago(time, 14)

  @doc """
  Look at each ticket of some listed workloads once: `fun.({repository, number}, newest, all)` is
  given the newest of the ticket's workloads read in full (nil when it has gone since it was
  listed) and every one of them as listed, and gives a list; those lists are joined.
  """
  @spec flat_map_tickets([%Workload{}], ({String.t(), integer()},
                                         %Workload{}
                                         | nil,
                                         [%Workload{}] ->
                                           [term()])) :: [term()]
  def flat_map_tickets(listed, fun) do
    listed
    |> Enum.group_by(&{&1.repository, &1.ticket_number})
    |> Enum.flat_map(fn {ticket, workloads} ->
      fun.(ticket, newest_in_full(workloads), workloads)
    end)
  end

  @doc "Listed workloads, found without their documents, as they are in full."
  @spec in_full([%Workload{}]) :: [%Workload{}]
  def in_full([]), do: []

  def in_full(workloads) do
    ids = Enum.map(workloads, & &1.id)
    found = Repo.all(from w in Workload, where: w.id in ^ids) |> Map.new(&{&1.id, &1})
    for w <- workloads, full = found[w.id], do: full
  end

  @doc """
  The workloads whose pull request is this change: the latest of each ticket, among those still
  awaiting settlement and those settled in the last fortnight. A webhook names a change, and this
  is how it finds the workload without asking the code host.
  """
  @spec for_change(String.t(), integer() | String.t(), :all | keyword()) :: [%Workload{}]
  def for_change(repository, number, parts \\ :all) do
    since = fortnight_before(DateTime.utc_now())
    url = "https://github.com/#{repository}/pull/#{number}"

    query =
      from w in Workload,
        where:
          w.repository == ^repository and w.state == "completed" and
            (is_nil(w.settled_at) or w.updated_at >= ^since) and
            change_run?(w.workload) and
            fragment("?->'pullRequest'->>'url' = ?", w.record, ^url),
        order_by: [w.inserted_at, w.id]

    query
    |> select_parts(parts)
    |> Repo.all()
    |> Enum.group_by(& &1.ticket_number)
    |> Enum.map(fn {_ticket, workloads} -> List.last(workloads) end)
  end

  @doc "A workload, or nil."
  @spec get(Ecto.UUID.t()) :: %Workload{} | nil
  def get(id), do: Repo.get(Workload, id)

  defp ticket_number(%{"ticket" => %{"number" => number}}) when is_integer(number),
    do: {:ok, number}

  defp ticket_number(%{"ticket" => %{"number" => number}}) when is_binary(number) do
    case Integer.parse(number) do
      {n, ""} when n > 0 -> {:ok, n}
      _ -> :error
    end
  end

  defp ticket_number(_), do: :error

  @terminal ~w(completed failed blocked timed_out cancelled not_needed limited pushed opening)

  @doc """
  The states in which a run is over: nothing more is leased or sent for it. Two of them can
  still be left by the control plane: a pushed branch's pull request is opened later, and a
  failed run that kept its branch goes back to waiting for it when its ticket is approved again.
  """
  def terminal_states, do: @terminal

  # The states in which a workload holds its ticket's branch.
  @in_flight ControlPlane.WorkloadState.running()

  # The key of the lock that serialises every claim, so that two claims at once cannot each see
  # the ticket free and each take a workload for it.
  @claim_lock 331_001

  @doc "Wait for the lock that serialises claims; held until the transaction ends."
  @spec lock_claims() :: :ok
  def lock_claims do
    Repo.query!("SELECT pg_advisory_xact_lock($1)", [@claim_lock])
    :ok
  end

  @doc """
  A condition on a query whose workload has the binding `:w`: the workload may be given now. A
  review never changes the branch, so it always may; any other workload may not while another
  that is not a review is under way for the same ticket. The one home of the
  one-workload-per-ticket rule.
  """
  def branch_free do
    dynamic(
      [w: w],
      review?(w.workload) or
        not exists(
          from(o in ControlPlane.Workload,
            where:
              o.repository == parent_as(:w).repository and
                o.ticket_number == parent_as(:w).ticket_number and
                o.id != parent_as(:w).id and
                o.state in ^@in_flight and
                not review?(o.workload),
            select: 1
          )
        )
    )
  end

  @doc """
  Take a queued workload to run, once. A workload that is not queued (it is running, or has
  ended, or another job has it) is not taken again. One whose ticket's branch is held by another
  workload is not taken: `:ticket_busy`, and it stays queued.
  """
  @spec claim(Ecto.UUID.t()) ::
          {:ok, %Workload{}} | :already_claimed | :ticket_busy | :held | :unknown
  def claim(id) do
    result =
      Repo.transaction(fn ->
        lock_claims()
        eligible = ControlPlane.Scheduling.eligible(local_slots())

        {count, rows} =
          Repo.update_all(
            from(w in Workload,
              as: :w,
              where: w.id == ^id and w.state == "queued",
              where: ^branch_free(),
              where: ^eligible,
              select: w
            ),
            set: [
              state: "preparing",
              claimed_at: DateTime.utc_now(),
              updated_at: DateTime.utc_now()
            ]
          )

        if count == 1, do: {:ok, hd(rows)}, else: why_not_claimed(id)
      end)

    {:ok, outcome} = result
    outcome
  end

  # Why a workload that was asked for was not taken: it is not there, it is held by what a claim
  # may not give, another run of its ticket is under way, or it was taken already.
  defp why_not_claimed(id) do
    case get(id) do
      nil -> :unknown
      %Workload{state: "queued"} -> if free?(id), do: :held, else: :ticket_busy
      %Workload{} -> :already_claimed
    end
  end

  # How many runs the local runner has under way at once.
  defp local_slots do
    # The queues are off altogether in some settings, which is not a list of them.
    case Application.get_env(:control_plane, Oban, [])[:queues] do
      queues when is_list(queues) -> queues[:workloads] || 1
      _ -> 1
    end
  end

  defp free?(id),
    do: Repo.exists?(from(w in Workload, as: :w, where: w.id == ^id, where: ^branch_free()))

  @doc """
  Cancel the ticket's other queued runs of a change, which a newer request replaces. Reviews,
  judging and questions are not runs of a change and wait on.
  """
  @spec replace_queued(%Workload{}) :: :ok
  def replace_queued(%Workload{} = newer) do
    now = DateTime.utc_now()

    if ControlPlane.WorkloadKind.of(newer.workload) in ["implementation", "revision"] do
      Repo.update_all(
        from(w in Workload,
          where:
            w.repository == ^newer.repository and w.ticket_number == ^newer.ticket_number and
              w.id != ^newer.id and w.state == "queued" and
              change_run?(w.workload)
        ),
        set: [
          state: "cancelled",
          reason: "replaced by a newer request",
          finished_at: now,
          updated_at: now
        ]
      )
    end

    :ok
  end

  @doc "Put a claimed workload back on the queue, because the executor could not be started."
  @spec release(Ecto.UUID.t()) :: :ok
  def release(id) do
    Repo.update_all(from(w in Workload, where: w.id == ^id and w.state == "preparing"),
      set: [state: "queued", updated_at: DateTime.utc_now()]
    )

    :ok
  end

  @doc """
  End a workload that has not ended as failed, with the reason. A workload that has
  already ended keeps the end it has.
  """
  @spec fail(Ecto.UUID.t(), String.t()) :: :ok
  def fail(id, reason) do
    now = DateTime.utc_now()

    Repo.update_all(
      from(w in Workload, where: w.id == ^id and w.state not in ^@terminal),
      set: [
        state: "failed",
        reason: ControlPlane.Clean.deep(reason),
        finished_at: now,
        updated_at: now
      ]
    )

    :ok
  end

  @doc """
  End a workload that has not ended as cancelled, with the reason. A workload that has already
  ended keeps the end it has.
  """
  @spec cancel(Ecto.UUID.t(), String.t()) :: :ok
  def cancel(id, reason) do
    now = DateTime.utc_now()

    Repo.update_all(
      from(w in Workload, where: w.id == ^id and w.state not in ^@terminal),
      set: [
        state: "cancelled",
        reason: ControlPlane.Clean.deep(reason),
        finished_at: now,
        updated_at: now
      ]
    )

    :ok
  end

  @doc """
  Keep why a completed workload's pull request was refused, as its reason: it stays completed,
  and the next attempt at the ticket is told the reason.
  """
  @spec keep_refusal(Ecto.UUID.t(), String.t()) :: :ok
  def keep_refusal(id, reason) do
    Repo.update_all(
      from(w in Workload, where: w.id == ^id and w.state == "completed"),
      set: [reason: ControlPlane.Clean.deep(reason), updated_at: DateTime.utc_now()]
    )

    :ok
  end

  @doc """
  End a workload as not needed, with the reason: it had nothing left to do, which is no
  failure. It may replace a failure that was only a symptom of that (a revision that could not
  check out a branch that merged and was deleted), but never an end that was real.
  """
  @spec not_needed(Ecto.UUID.t(), String.t()) :: :ok
  def not_needed(id, reason) do
    now = DateTime.utc_now()

    Repo.update_all(
      from(w in Workload,
        where:
          w.id == ^id and
            (w.state not in ^@terminal or w.state in ^ControlPlane.WorkloadState.failed())
      ),
      set: [
        state: "not_needed",
        reason: ControlPlane.Clean.deep(reason),
        finished_at: now,
        updated_at: now
      ]
    )

    :ok
  end

  @doc """
  Keep the run record the executor wrote. A completeness verdict in it is kept as the runtime
  reads it (`ControlPlane.CompletenessVerdict`), with what the model wrote beside it.
  """
  @spec keep_record(Ecto.UUID.t(), map()) :: :ok
  def keep_record(id, record) do
    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [
        record: record |> ControlPlane.Clean.deep() |> read_verdict(),
        updated_at: DateTime.utc_now()
      ]
    )

    write_ledger(id)
    ControlPlane.Trace.export(id)
    :ok
  end

  defp read_verdict(%{"completeness" => %{} = verdict} = record),
    do: %{record | "completeness" => ControlPlane.CompletenessVerdict.normalise(verdict)}

  defp read_verdict(record), do: record

  # What the run spent goes in the ledger once its record is kept. The record is the source of
  # truth, so a ledger that could not be written does not fail keeping it: the backfill
  # repairs it.
  defp write_ledger(id) do
    ControlPlane.Ledger.record(get(id))
  rescue
    error ->
      Logger.error("could not write the ledger for workload #{id}: #{Exception.message(error)}")
  end

  @doc "How many times the ticket has been started again."
  @spec restarts(String.t(), integer()) :: non_neg_integer()
  def restarts(repository, number) do
    for_ticket(repository, number, workload: ["restart"])
    |> Enum.map(&WorkloadView.restart/1)
    |> Enum.max(fn -> 0 end)
  end

  @doc """
  End what the ticket had before it starts again: queued runs are cancelled and what has not
  been settled is, so that the pull request closed for it is not looked at again.
  """
  @spec end_for_restart(String.t(), integer()) :: :ok
  def end_for_restart(repository, number) do
    now = DateTime.utc_now()

    Repo.update_all(
      from(w in Workload,
        where: w.repository == ^repository and w.ticket_number == ^number and w.state == "queued"
      ),
      set: [
        state: "cancelled",
        reason: "the ticket was started again",
        finished_at: now,
        updated_at: now
      ]
    )

    Repo.update_all(
      from(w in Workload,
        where: w.repository == ^repository and w.ticket_number == ^number and is_nil(w.settled_at)
      ),
      set: [settled_at: now, updated_at: now]
    )

    :ok
  end

  @doc """
  The ticket's newest run that was to change something: not a review, an evaluation of the
  goal or a step of the questioning, none of which does the ticket's work.
  """
  @spec newest_change_run(String.t(), integer()) :: %Workload{} | nil
  def newest_change_run(repository, number) do
    Repo.one(
      from w in Workload,
        where:
          w.repository == ^repository and w.ticket_number == ^number and
            change_run?(w.workload),
        order_by: [desc: w.inserted_at, desc: w.id],
        limit: 1
    )
  end

  @doc """
  The ticket's newest run, when it pushed its branch and opened no pull request: its record
  keeps what to open one from. Nil when the newest run did anything else.
  """
  @spec unopened_pull_request(String.t(), integer()) :: %Workload{} | nil
  def unopened_pull_request(repository, number) do
    newest = newest_change_run(repository, number)

    with %Workload{state: state, record: %{"pushedBranch" => %{"branch" => branch}}}
         when state in ["failed", "pushed", "opening"] and is_binary(branch) <- newest,
         nil <- WorkloadView.pull_request_url(newest) do
      newest
    else
      _ -> nil
    end
  end

  @doc "Put a workload with a pushed branch back to waiting for its pull request, as approved at `approved_at`."
  @spec await_opening(%Workload{}, DateTime.t()) :: :ok
  def await_opening(%Workload{} = workload, approved_at) do
    Repo.update_all(
      from(w in Workload, where: w.id == ^workload.id and w.state in ["failed", "pushed"]),
      set: [
        state: "pushed",
        settled_at: nil,
        resumed_for: approved_at,
        updated_at: DateTime.utc_now()
      ]
    )

    :ok
  end

  # One call to find an open pull request and one to open it for each, so a pass makes at most
  # forty. A run is rarely in this state, so twenty only bounds a bad day. What is left over is
  # tried first by the next pass.
  @opened_each_pass 20

  @doc """
  Workloads that ended with their branch pushed and no pull request open, no more than a pass
  tries, the longest untried first so that ones which keep being refused do not hide the rest.
  Only their ids are read. A claimed one is not among them: a claim left by a control plane
  that stopped is released when the next one starts.
  """
  @spec awaiting_pull_request() :: [%Workload{}]
  def awaiting_pull_request, do: Repo.all(awaiting_pull_request_query())

  @doc false
  def awaiting_pull_request_query do
    from w in Workload,
      as: :gated,
      # A settled one belongs to a ticket that has since ended: nothing is opened for it.
      where: w.state == "pushed" and is_nil(w.settled_at),
      where: not exists(held_lease()),
      order_by: [asc: w.updated_at, asc: w.id],
      limit: @opened_each_pass,
      select: %Workload{id: w.id, ticket_number: w.ticket_number}
  end

  @doc """
  Make a workload the delivery of an epic's integration branch: it ran nothing, and ended with
  that branch pushed, so the pull request is opened for it as for any workload that pushed. Its
  record says so, so that a reader can tell it from one an agent made.
  """
  @spec keep_assembly(Ecto.UUID.t(), String.t(), String.t(), String.t()) :: :ok
  def keep_assembly(id, branch, title, body) do
    now = DateTime.utc_now()

    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [
        state: "pushed",
        started_at: now,
        finished_at: now,
        updated_at: now,
        assembly_branch: branch,
        record: %{
          "outcome" => "OUTCOME_COMPLETED",
          "pushedBranch" => %{"branch" => branch, "title" => title, "body" => body}
        }
      ]
    )

    :ok
  end

  @doc """
  Make the delivery workload of an epic's integration branch in one step: it is made and put into
  `pushed` in one transaction, so it is never in the queue where a worker could claim it, and a
  failure leaves no workload behind. See `keep_assembly/4`.
  """
  @spec create_assembly(map(), String.t(), String.t(), String.t()) ::
          {:ok, %Workload{}} | {:error, term()}
  def create_assembly(built, branch, title, body) do
    Repo.transaction(fn ->
      with {:ok, record} <- create(built),
           :ok <- keep_assembly(record.id, branch, title, body) do
        get(record.id)
      else
        {:error, reason} -> Repo.rollback(reason)
      end
    end)
  rescue
    # The database allows one delivery for an epic. Two passes that both saw nothing to deliver
    # race to make it, and the one that loses is told so, whole: its workload is not kept.
    error in Postgrex.Error ->
      case error.postgres do
        %{code: :unique_violation, constraint: "workloads_one_delivery_per_epic"} ->
          {:error, :already_assembled}

        _ ->
          reraise error, __STACKTRACE__
      end
  end

  @doc """
  Release the claims a control plane that stopped left on pushed workloads, so the next pass
  opens them. Only a claim last made before `started_at` is released.
  """
  @spec release_claims(DateTime.t()) :: non_neg_integer()
  def release_claims(started_at) do
    {count, _} =
      Repo.update_all(
        from(w in Workload, where: w.state == "opening" and w.updated_at < ^started_at),
        set: [state: "pushed", updated_at: DateTime.utc_now()]
      )

    count
  end

  @doc """
  Open the pull request of a workload whose branch is pushed, by `open`, which is given the
  workload and answers the pull request's address and number. No row lock or transaction is held
  while `open` calls the code host: the workload is claimed first, by moving it to the
  opening state so another pass finds it claimed, then `open` is called, then the result is recorded.
  If `open` fails the claim is released so the next pass tries again. A workload that is not
  waiting, or is claimed by another pass, is left.
  """
  @spec finish_pushed(Ecto.UUID.t(), (%Workload{} -> {:ok, map()} | {:error, String.t()})) ::
          :ok | :not_waiting | {:error, String.t()}
  def finish_pushed(id, open) do
    case claim_pushed(id) do
      nil ->
        :not_waiting

      %Workload{} = workload ->
        open_claimed(workload, open)
    end
  end

  # Whatever goes wrong after the claim, in the call or in keeping what it answered, the claim
  # is let go, so that a later pass tries again without waiting for a restart.
  defp open_claimed(%Workload{id: id} = workload, open) do
    with {:ok, pull_request} <- open.(workload) do
      record = Map.put(workload.record || %{}, "pullRequest", pull_request)

      # The reason said why there was no pull request. Kept, it would read to the next attempt
      # as the lenses having refused the run.
      leave_opening(id,
        state: "completed",
        reason: nil,
        record: ControlPlane.Clean.deep(record)
      )
    else
      {:error, message} ->
        leave_opening(id, state: "pushed")
        {:error, message}
    end
  rescue
    exception ->
      ControlPlane.Backpressure.failed(exception)
      leave_opening(id, state: "pushed")
      {:error, Exception.message(exception)}
  end

  defp leave_opening(id, changes) do
    Repo.update_all(from(w in Workload, where: w.id == ^id and w.state == "opening"),
      set: [updated_at: DateTime.utc_now()] ++ changes
    )

    :ok
  end

  defp claim_pushed(id) do
    {count, claimed} =
      Repo.update_all(
        from(w in Workload,
          as: :gated,
          where: w.id == ^id and w.state == "pushed",
          where: not exists(held_lease()),
          select: w
        ),
        set: [state: "opening", updated_at: DateTime.utc_now()]
      )

    if count == 1, do: hd(claimed)
  end

  @doc """
  The workloads that completed with a pull request and whose ticket has not been
  settled yet, oldest first.
  """
  def awaiting_settlement do
    Repo.all(awaiting_settlement_query())
  end

  @doc "The same, listed without their documents; `in_full/1` reads each when its turn comes."
  @spec awaiting_settlement_listed() :: [%Workload{}]
  def awaiting_settlement_listed do
    awaiting_settlement_query() |> select_parts([]) |> Repo.all()
  end

  @doc "The same, for one repository, chosen by the database rather than after loading all."
  @spec awaiting_settlement(String.t(), :all | keyword()) :: [%Workload{}]
  def awaiting_settlement(repository, parts \\ :all) do
    from(w in awaiting_settlement_query(), where: w.repository == ^repository)
    |> select_parts(parts)
    |> Repo.all()
  end

  defp awaiting_settlement_query do
    from(w in Workload,
      as: :gated,
      where:
        w.state == "completed" and is_nil(w.settled_at) and
          fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
      where: not exists(held_lease()),
      order_by: [asc: w.inserted_at, asc: w.id]
    )
  end

  @doc "Whether an executor still holds the workload: its lease is not let go, lapsed or not."
  @spec lease_held?(Ecto.UUID.t()) :: boolean()
  def lease_held?(id),
    do:
      Repo.exists?(
        from(l in ControlPlane.WorkloadLease, where: l.workload_id == ^id and l.active)
      )

  # An executor still holds the workload: its lease is not let go, whether or not it has lapsed.
  # Nothing lands for a workload that has not said how it ended and been let go, so a lease that
  # lapsed is dealt with by the sweep first.
  defp held_lease do
    from(l in ControlPlane.WorkloadLease,
      where: l.workload_id == parent_as(:gated).id and l.active,
      select: 1
    )
  end

  @doc """
  Which of these workloads still need the workspace a worker made for them: those not yet
  ended, which a lease may be held on or a queue may give again, and those that completed with
  a pull request that is not settled, which a revision may resume, and those the usage limit
  stopped, whose work queued again continues from what they left, until that has ended or the
  ticket has. Ids that are not workloads are not held.
  """
  @spec held([String.t()]) :: [Ecto.UUID.t()]
  def held(ids) do
    Repo.all(
      from w in Workload,
        as: :held,
        where:
          w.id in ^ids and
            (w.state not in ^@terminal or
               (w.state == "completed" and is_nil(w.settled_at) and
                  fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record)) or
               (w.state == "limited" and is_nil(w.settled_at) and
                  not exists(
                    from c in Workload,
                      where: c.parent_id == parent_as(:held).id and c.state in ^@terminal
                  ))),
        select: w.id
    )
  end

  @doc """
  The tickets of these repositories whose newest workload has ended and has not been settled,
  however it ended, save one that completed with a pull request, which settling that pull
  request is for. A board shows them until they are settled.
  """
  @spec unsettled_ended([String.t()]) :: [{String.t(), integer()}]
  def unsettled_ended(repositories) do
    latest =
      from w in Workload,
        # A review reads the change and does none of the ticket's work, so it is never the
        # ticket's newest run.
        where: w.repository in ^repositories and not review?(w.workload),
        distinct: [w.repository, w.ticket_number],
        order_by: [w.repository, w.ticket_number, desc: w.inserted_at, desc: w.id],
        select: %{
          repository: w.repository,
          number: w.ticket_number,
          state: w.state,
          settled_at: w.settled_at,
          has_pull_request: fragment("coalesce(?->'pullRequest'->>'url', '') <> ''", w.record)
        }

    Repo.all(
      from l in subquery(latest),
        where:
          l.state in ^terminal_states() and is_nil(l.settled_at) and
            not (l.state == "completed" and l.has_pull_request),
        select: {l.repository, l.number}
    )
  end

  @doc "The tickets of these repositories with a workload waiting to be taken."
  @spec queued_tickets([String.t()]) :: [{String.t(), integer()}]
  def queued_tickets(repositories) do
    Repo.all(
      from(w in Workload,
        where: w.repository in ^repositories and w.state == "queued",
        distinct: true,
        select: {w.repository, w.ticket_number}
      )
    )
  end

  @doc "Settle every workload of a ticket that is not settled: nothing is left for anyone to do on it."
  @spec settle_ticket(String.t(), integer()) :: :ok
  def settle_ticket(repository, number) do
    now = DateTime.utc_now()

    Repo.update_all(
      from(w in Workload,
        where: w.repository == ^repository and w.ticket_number == ^number and is_nil(w.settled_at)
      ),
      set: [settled_at: now, updated_at: now]
    )

    :ok
  end

  @doc """
  Record that the ticket has closed: it no longer counts as open, and blocks nothing and waits
  for nothing. Settling says only that the pass has nothing more to look at, so the two are
  kept apart.
  """
  @spec close_ticket(String.t(), integer()) :: :ok
  def close_ticket(repository, number) do
    Repo.update_all(
      from(w in Workload,
        where:
          w.repository == ^repository and w.ticket_number == ^number and
            is_nil(w.ticket_closed_at)
      ),
      set: [ticket_closed_at: DateTime.utc_now()]
    )

    ControlPlane.Scheduling.closed(repository, number)
  end

  @doc "The ticket was reopened, so it counts again if any run of it was ever given."
  @spec reopen_ticket(String.t(), integer()) :: :ok
  def reopen_ticket(repository, number) do
    Repo.update_all(
      from(w in Workload, where: w.repository == ^repository and w.ticket_number == ^number),
      set: [ticket_closed_at: nil]
    )

    :ok
  end

  @doc "Those of these tickets whose newest run that is not a review judges what was merged."
  @spec being_judged([{String.t(), integer()}]) :: MapSet.t({String.t(), integer()})
  def being_judged(tickets) do
    latest =
      from w in for_tickets(Workload, tickets),
        where: not review?(w.workload),
        distinct: [w.repository, w.ticket_number],
        order_by: [w.repository, w.ticket_number, desc: w.inserted_at, desc: w.id],
        select: %{
          repository: w.repository,
          number: w.ticket_number,
          judging: fragment("(?->'completeness') IS NOT NULL", w.workload)
        }

    from(l in subquery(latest), where: l.judging, select: {l.repository, l.number})
    |> Repo.all()
    |> MapSet.new()
  end

  @doc "Those of these tickets with a run waiting or being worked."
  @spec under_way([{String.t(), integer()}]) :: MapSet.t({String.t(), integer()})
  def under_way(tickets) do
    live = ControlPlane.WorkloadState.active()

    from(w in for_tickets(Workload, tickets),
      where: w.state in ^live,
      distinct: true,
      select: {w.repository, w.ticket_number}
    )
    |> Repo.all()
    |> MapSet.new()
  end

  @doc "Record that the ticket was settled."
  def settle(id) do
    Repo.update_all(from(w in Workload, where: w.id == ^id and is_nil(w.settled_at)),
      set: [settled_at: DateTime.utc_now(), updated_at: DateTime.utc_now()]
    )

    :ok
  end

  @doc """
  Claim the writing of what this workload found on its pull request. `:ok` for the one
  caller that gets it, `:already` for any other, so it is written once.
  """
  @spec claim_report(Ecto.UUID.t()) :: :ok | :already
  def claim_report(id) do
    now = DateTime.utc_now()

    case Repo.update_all(
           from(w in Workload, where: w.id == ^id and is_nil(w.reported_at)),
           set: [reported_at: now, updated_at: now]
         ) do
      {1, _} -> :ok
      _ -> :already
    end
  end

  @doc "Keep where the comment that was written for this workload can be read."
  @spec keep_report_url(Ecto.UUID.t(), String.t()) :: :ok
  def keep_report_url(id, url) when is_binary(url) do
    Repo.update_all(from(w in Workload, where: w.id == ^id), set: [report_url: url])
    :ok
  end

  @doc "Give the claim back, because the comment could not be written, so it is tried again."
  @spec release_report(Ecto.UUID.t()) :: :ok
  def release_report(id) do
    Repo.update_all(from(w in Workload, where: w.id == ^id), set: [reported_at: nil])
    :ok
  end

  @doc "Record that the check of this name on the workload's pull request was re-run."
  def count_rerun(id, name), do: bump(id, :reruns, name)

  @doc "Record that a settle pass could not read the log of this check run."
  def count_unread_log(id, check_run_id), do: bump(id, :unread_logs, to_string(check_run_id))

  defp bump(id, field, key) do
    Repo.update_all(
      from(w in Workload,
        where: w.id == ^id,
        update: [
          set: [
            {^field,
             fragment(
               "jsonb_set(coalesce(?, '{}'::jsonb), ARRAY[?::text], to_jsonb(coalesce((? ->> ?)::int, 0) + 1))",
               field(w, ^field),
               ^key,
               field(w, ^field),
               ^key
             )},
            {:updated_at, ^DateTime.utc_now()}
          ]
        ]
      ),
      []
    )

    :ok
  end

  @doc """
  Take the right to record the ticket's aim for this head of the pull request. `:ok` for the one
  caller that got it, `:already` for any other, so a head is recorded once.
  """
  @spec claim_aim(Ecto.UUID.t(), String.t()) :: :ok | :already
  def claim_aim(id, head) do
    {count, _} =
      Repo.update_all(
        from(w in Workload,
          where: w.id == ^id and not fragment("coalesce(?, '{}'::jsonb) \\? ?", w.aims, ^head),
          update: [
            set: [
              aims:
                fragment(
                  "jsonb_set(coalesce(?, '{}'::jsonb), ARRAY[?::text], '{\"state\":\"pending\"}'::jsonb)",
                  w.aims,
                  ^head
                ),
              updated_at: ^DateTime.utc_now()
            ]
          ]
        ),
        []
      )

    if count == 1, do: :ok, else: :already
  end

  @doc "Keep what was found of the aim for a head: its state and the sentence recorded."
  @spec keep_aim(Ecto.UUID.t(), String.t(), String.t(), String.t()) :: :ok
  def keep_aim(id, head, state, text) do
    value = %{"state" => state, "text" => text}

    Repo.update_all(
      from(w in Workload,
        where: w.id == ^id,
        update: [
          set: [
            aims:
              fragment(
                "jsonb_set(coalesce(?, '{}'::jsonb), ARRAY[?::text], ?::jsonb)",
                w.aims,
                ^head,
                ^value
              ),
            updated_at: ^DateTime.utc_now()
          ]
        ]
      ),
      []
    )

    :ok
  end

  @doc "Give the right to record the aim for this head back, when the comment could not be written."
  @spec release_aim(Ecto.UUID.t(), String.t()) :: :ok
  def release_aim(id, head) do
    Repo.update_all(
      from(w in Workload,
        where: w.id == ^id,
        update: [set: [aims: fragment("coalesce(?, '{}'::jsonb) - ?::text", w.aims, ^head)]]
      ),
      []
    )

    :ok
  end

  @doc """
  The workloads a workload was revised from, oldest first, ending with it: the
  original, then each revision of its pull request.
  """
  @spec chain(%Workload{}) :: [%Workload{}]
  def chain(%Workload{} = workload), do: chain(workload, [workload])

  defp chain(%Workload{parent_id: nil}, acc), do: acc

  defp chain(%Workload{parent_id: parent_id}, acc) do
    case get(parent_id) do
      nil -> acc
      parent -> chain(parent, [parent | acc])
    end
  end

  @doc """
  Keep a review of a workload's pull request and put it on the queue, both or
  neither. The workload it reviews is not settled by this: a review reads, and what
  it says is for the pull request's own ticket to weigh.
  """
  @spec start_review(%Workload{}, map(), keyword()) :: {:ok, %Workload{}} | {:error, term()}
  def start_review(%Workload{} = workload, review, options \\ []) do
    Repo.transaction(fn ->
      with {:ok, child} <-
             create(review, parent: workload.id, athenaeum_ref: options[:athenaeum_ref]),
           {:ok, _job} <- ControlPlane.Runner.enqueue(child.id) do
        child
      else
        {:error, reason} -> Repo.rollback(reason)
      end
    end)
  end

  @doc """
  Hand a workload's pull request on to a revision: keep the revision, put it on the
  queue, and mark the workload settled, all or none, so that a revision is started
  once and a workload that was handed on is never judged again. The revision is given the
  time the ticket text was read, and the latest edit the ticket was told it does not use
  (`told`, or the one the workload already carried).
  """
  @spec hand_on(%Workload{}, map(), DateTime.t() | nil) :: {:ok, %Workload{}} | {:error, term()}
  def hand_on(%Workload{} = workload, revision, told \\ nil) do
    Repo.transaction(fn ->
      # Taken first, so that of two passes deciding at once only one goes on.
      with :ok <- take_for_hand_on(workload.id),
           {:ok, child} <-
             create(revision,
               parent: workload.id,
               budget_base: workload.budget_base,
               ticket_read_at: ticket_read_at(workload),
               edit_told_at: told || edit_told_at(workload)
             ),
           :ok <- replace_queued(child),
           {:ok, _job} <- ControlPlane.Runner.enqueue(child.id) do
        child
      else
        {:error, reason} -> Repo.rollback(reason)
      end
    end)
  end

  @doc """
  Queue the work of a limited workload again, as a workload of its own: the same request under
  a new id, a child of the one the limit stopped, so each attempt keeps its own events and
  spend. One copy however often it is asked, which `:already` says. A workload this machine
  runs is held until `resets_at`; an executor's worker holds itself back.
  """
  @spec queue_again(%Workload{}, DateTime.t() | nil) :: {:ok, %Workload{}} | :already
  def queue_again(%Workload{state: "limited"} = limited, resets_at) do
    result =
      Repo.transaction(fn ->
        # The row is locked, so that of two asking at once only one finds no copy.
        Repo.one(
          from(w in Workload, where: w.id == ^limited.id, select: w.id, lock: "FOR UPDATE")
        )

        # A limited run opened nothing that could have children, so any child is the copy.
        if Repo.exists?(from(w in Workload, where: w.parent_id == ^limited.id)) or
             asked_again?(limited),
           do: Repo.rollback(:already)

        document = Map.put(limited.workload, "id", Ecto.UUID.generate())

        with {:ok, copy} <-
               create(document,
                 parent: limited.id,
                 budget_base: limited.budget_base,
                 athenaeum_ref: get_in(limited.provenance || %{}, ["athenaeumRef"]),
                 ticket_read_at: ticket_read_at(limited),
                 edit_told_at: edit_told_at(limited)
               ),
             {:ok, _job} <- ControlPlane.Runner.enqueue(copy.id, resets_at) do
          copy
        else
          {:error, reason} -> Repo.rollback(reason)
        end
      end)

    case result do
      {:ok, copy} -> {:ok, copy}
      {:error, :already} -> :already
    end
  end

  # A review is asked by whichever settle pass finds it missing, and one may have done so
  # between the limit stopping this one and its being queued again.
  defp asked_again?(%Workload{workload: %{"review" => review}} = limited) do
    Repo.exists?(
      from w in Workload,
        where:
          w.repository == ^limited.repository and w.id != ^limited.id and
            w.inserted_at >= ^limited.inserted_at and
            fragment("?->'review'->>'lens' = ?", w.workload, ^to_string(review["lens"])) and
            fragment(
              "?->'review'->>'pullRequestNumber' = ?",
              w.workload,
              ^to_string(review["pullRequestNumber"])
            ) and
            fragment(
              "coalesce(?->'repository'->>'baseCommit', '') = ?",
              w.workload,
              ^to_string(get_in(limited.workload, ["repository", "baseCommit"]))
            )
    )
  end

  defp asked_again?(_limited), do: false

  defp take_for_hand_on(id) do
    case Repo.update_all(from(w in Workload, where: w.id == ^id and is_nil(w.settled_at)),
           set: [settled_at: DateTime.utc_now(), updated_at: DateTime.utc_now()]
         ) do
      {1, _} -> :ok
      {0, _} -> {:error, :already_handed_on}
    end
  end

  # --- reads made for other modules, kept here so that every query of the table is in one place ---

  @doc "The repositories that have a run a person can label: a review, a judging, or a run that records findings or judgements."
  @spec judged_repositories() :: [String.t()]
  def judged_repositories do
    Repo.all(
      from w in Workload,
        where:
          review?(w.workload) or completeness?(w.workload) or
            fragment("?->'prepushFindings' IS NOT NULL", w.record) or
            fragment("?->'skillJudgements' IS NOT NULL", w.record) or
            fragment("?->'actionJudgements' IS NOT NULL", w.record),
        distinct: true,
        select: w.repository
    )
  end

  @doc """
  The model asked for, the models that answered and the release of each of a repository's newest
  `limit` runs, as `{id, asked, answered, release}`.
  """
  @spec made_under(String.t(), pos_integer()) :: [{Ecto.UUID.t(), term(), term(), term()}]
  def made_under(repository, limit) do
    Repo.all(
      from w in Workload,
        where: w.repository == ^repository,
        order_by: [desc: w.inserted_at],
        limit: ^limit,
        select:
          {w.id, fragment("?->'runtime'->>'model'", w.workload),
           fragment("?->'modelsAnswered'", w.record),
           fragment("?->>'athenaeumRef'", w.provenance)}
    )
  end

  @doc "The newest `limit` reviews of a repository that approved the change, as the labelling queue reads them."
  @spec lens_approvals(String.t(), pos_integer()) :: [map()]
  def lens_approvals(repository, limit) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and review?(w.workload) and not repeat?(w.provenance) and
            w.state == "completed" and fragment("?->'review'->>'verdict' = 'approved'", w.record),
        order_by: [desc: w.inserted_at],
        limit: ^limit,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          lens: fragment("?->'review'->>'lens'", w.record),
          pull_request: fragment("?->'review'->>'pullRequestNumber'", w.workload),
          commit: fragment("?->'review'->>'commit'", w.record)
        }
    )
  end

  @doc """
  The newest `limit` runs of a repository whose record holds a non-empty list under the key
  `field`, each as its id, ticket and that list.
  """
  @spec with_judgements(String.t(), String.t(), pos_integer()) :: [map()]
  def with_judgements(repository, field, limit) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and
            fragment("?->(?::text) IS NOT NULL", w.record, ^field) and
            fragment("jsonb_array_length(?->(?::text)) > 0", w.record, ^field),
        order_by: [desc: w.inserted_at],
        limit: ^limit,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          judgements: fragment("?->(?::text)", w.record, ^field)
        }
    )
  end

  @doc "The runs that have a record and no row in the spend ledger."
  @spec without_ledger_rows() :: [%Workload{}]
  def without_ledger_rows do
    Repo.all(
      from w in Workload,
        as: :workload,
        where: not is_nil(w.record),
        where:
          not exists(
            from e in ControlPlane.SpendEntry,
              where: e.workload_id == parent_as(:workload).id,
              select: 1
          ),
        order_by: [w.inserted_at, w.id]
    )
  end

  @doc "The query for the causes of the runs a harness diagnosed since `since`, the most recently seen first, at most `limit`."
  @spec known_causes_query(DateTime.t(), pos_integer()) :: Ecto.Query.t()
  def known_causes_query(since, limit) do
    from w in Workload,
      where:
        w.inserted_at > ^since and
          fragment("?->'diagnosis'->>'harness' = 'true'", w.record) and
          fragment("coalesce(?->'diagnosis'->>'cause', '') <> ''", w.record),
      group_by: fragment("1"),
      order_by: [desc: max(w.inserted_at)],
      limit: ^limit,
      select: fragment("?->'diagnosis'->>'cause'", w.record)
  end

  @doc """
  The query for each ticket's newest run that a harness diagnosed with `cause` since `since`; of
  each run only its diagnosis is read, not its request or the rest of its record.
  """
  @spec stopped_by_query(String.t(), DateTime.t()) :: Ecto.Query.t()
  def stopped_by_query(cause, since) do
    from w in Workload,
      where:
        w.inserted_at > ^since and
          fragment("?->'diagnosis'->>'harness' = 'true'", w.record) and
          fragment("?->'diagnosis'->>'cause' = ?", w.record, ^cause),
      distinct: [w.repository, w.ticket_number],
      order_by: [w.repository, w.ticket_number, desc: w.inserted_at],
      select: %Workload{
        id: w.id,
        repository: w.repository,
        ticket_number: w.ticket_number,
        record: fragment("jsonb_build_object('diagnosis', ?->'diagnosis')", w.record)
      }
  end

  @doc """
  How many actions the guardrails refused, by the day the run ended and the layer that refused
  them, over the runs that finished in `[from, to]`, as `{day, layer, count}`.
  """
  @spec refusals_by_day(DateTime.t(), DateTime.t()) :: [{Date.t(), String.t() | nil, integer()}]
  def refusals_by_day(from, to) do
    Repo.all(
      from(w in Workload,
        cross_join: r in fragment("jsonb_array_elements(?->'refused')", w.record),
        where: w.finished_at >= ^from and w.finished_at <= ^to,
        where: fragment("jsonb_typeof(?->'refused') = 'array'", w.record),
        group_by: [
          fragment("(? AT TIME ZONE 'UTC')::date", w.finished_at),
          fragment("?->>'layer'", r)
        ],
        select:
          {fragment("(? AT TIME ZONE 'UTC')::date", w.finished_at), fragment("?->>'layer'", r),
           count()}
      )
    )
  end

  @doc """
  The runs of a repository that make a change and opened a pull request, made on or after
  `from`, the first opened first and a revision after what it revised, as `%{id, ticket, url}`.
  """
  @spec change_runs_with_pull_request(String.t(), DateTime.t()) :: [map()]
  def change_runs_with_pull_request(repository, from) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and change_run?(w.workload) and w.inserted_at >= ^from and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        order_by: [
          fragment("?->'revision' IS NOT NULL", w.workload),
          w.inserted_at,
          w.id
        ],
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          url: fragment("?->'pullRequest'->>'url'", w.record)
        }
    )
  end

  @doc """
  The address of the pull request each change run that completed on or after `since` opened, as
  `%{repository, url}`, for one repository or, given none, all.
  """
  @spec completed_pull_request_urls(DateTime.t(), String.t() | nil) :: [map()]
  def completed_pull_request_urls(since, repository \\ nil) do
    query =
      from w in Workload,
        where:
          w.state == "completed" and w.updated_at >= ^since and
            change_run?(w.workload) and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        select: %{repository: w.repository, url: fragment("?->'pullRequest'->>'url'", w.record)}

    query = if repository, do: where(query, [w], w.repository == ^repository), else: query

    Repo.all(query)
  end

  @doc """
  Every run of the tickets whose first run was made on or after `since`, oldest first, with the
  columns the outcome measures read and not the request or the record.
  """
  @spec runs_of_tickets_begun_since(DateTime.t()) :: [map()]
  def runs_of_tickets_begun_since(since) do
    first_runs =
      from w in Workload,
        group_by: [w.repository, w.ticket_number],
        having: min(w.inserted_at) >= ^since,
        select: %{repository: w.repository, ticket_number: w.ticket_number}

    Repo.all(
      from w in Workload,
        join: k in subquery(first_runs),
        on: k.repository == w.repository and k.ticket_number == w.ticket_number,
        order_by: [w.inserted_at, w.id],
        select: %{
          id: w.id,
          repository: w.repository,
          number: w.ticket_number,
          state: w.state,
          at: w.inserted_at,
          kind:
            fragment(
              "(select k from unnest(?::text[]) with ordinality as t(k, n) where jsonb_exists(?, k) order by n limit 1)",
              type(^ControlPlane.WorkloadKind.fields(), {:array, :string}),
              w.workload
            ),
          lens: fragment("?->'review'->>'lens'", w.workload),
          body_length: fragment("char_length(?->'ticket'->>'body')", w.workload),
          sub_issues: fragment("?->'ticket'->>'subIssues'", w.workload),
          skills: fragment("?->'skills'", w.record),
          models: fragment("?->'modelsAnswered'", w.record),
          tag: fragment("?->'provenance'->>'athenaeumTag'", w.record),
          review_verdict: fragment("?->'review'->>'verdict'", w.record),
          verdict: fragment("?->'completeness'->>'verdict'", w.record),
          pull_request: fragment("?->'pullRequest'", w.record),
          landed: not is_nil(w.landed_elsewhere)
        }
    )
  end

  @doc "How many tickets had a pull request that merged in `[from, to)`."
  @spec merged_ticket_count(DateTime.t(), DateTime.t()) :: non_neg_integer()
  def merged_ticket_count(from, to) do
    Repo.one(
      from p in ControlPlane.PullRequest,
        join: w in Workload,
        on: w.repository == p.repository and pr_number(w.record) == p.number,
        where: p.state == "merged" and p.changed_at >= ^from and p.changed_at < ^to,
        select: count(fragment("DISTINCT (?, ?)", w.repository, w.ticket_number))
    )
  end

  @doc "How many runs were queued in `[from, to)`."
  @spec queued_between(DateTime.t(), DateTime.t()) :: non_neg_integer()
  def queued_between(from, to),
    do:
      Repo.aggregate(
        from(w in Workload, where: w.inserted_at >= ^from and w.inserted_at < ^to),
        :count
      )

  @doc """
  The runs that ended blocked with a question for a ticket that has had no run since (a later run
  is what an answer starts), the newest asked first.
  """
  @spec asking() :: [%Workload{}]
  def asking do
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
  end

  @doc """
  The completeness verdict of each completed run of a ticket that has one, oldest first, as the
  run, when it was given, the verdict and what triggered the judging.
  """
  @spec completeness_verdicts(String.t(), integer()) :: [map()]
  def completeness_verdicts(repository, number) do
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
  end

  @doc """
  Keep what settle handed to a person on the workload (`nil` clears it), with no answer yet. A
  hand-over written again starts again: whoever answered before is asked once more.
  """
  @spec keep_hand_over(Ecto.UUID.t(), [String.t()] | nil, String.t() | nil) :: :ok
  def keep_hand_over(workload_id, nil, _text), do: set_hand_over(workload_id, nil)

  def keep_hand_over(workload_id, names, text),
    do: set_hand_over(workload_id, %{"names" => names, "text" => text, "answer" => nil})

  @doc """
  Keep that the ticket's goal landed through another change: the commits that did, each with the
  pull request that carried it where its subject names one. The ticket is then met by another
  change, and is not counted as one that failed.
  """
  @spec keep_landed_elsewhere(Ecto.UUID.t(), map()) :: :ok
  def keep_landed_elsewhere(workload_id, %{} = landing) do
    Repo.update_all(from(w in Workload, where: w.id == ^workload_id),
      set: [landed_elsewhere: landing, updated_at: DateTime.utc_now()]
    )

    :ok
  end

  defp set_hand_over(workload_id, value) do
    Repo.update_all(from(w in Workload, where: w.id == ^workload_id),
      set: [hand_over: value, updated_at: DateTime.utc_now()]
    )

    :ok
  end

  @doc """
  Keep a person's answer to what a workload's pull request was handed over for: `answer` is
  `"confirm"` or `"wrong"`, with `reason`, who (`by`) and when (`at`). A wrong one also makes the
  workload awaiting settlement again, so the next pass revises what was handed over. One answer
  is kept at a time, the latest; a workload that handed nothing over is left as it is.
  """
  @spec answer_hand_over(Ecto.UUID.t(), map()) :: :ok | {:error, :not_handed_over}
  def answer_hand_over(workload_id, %{"answer" => answer} = given) do
    settled = if answer == "wrong", do: nil, else: :keep

    {count, _} =
      Repo.update_all(
        from(w in Workload, where: w.id == ^workload_id and not is_nil(w.hand_over)),
        set:
          [
            hand_over:
              dynamic(
                [w],
                fragment("? || ?", w.hand_over, type(^given, :map))
              ),
            updated_at: DateTime.utc_now()
          ] ++ if(settled == :keep, do: [], else: [settled_at: nil])
      )

    if count == 1, do: :ok, else: {:error, :not_handed_over}
  end

  @doc "Keep a person's answer on the run that asked the question."
  @spec keep_answer(Ecto.UUID.t(), String.t()) :: :ok
  def keep_answer(workload_id, answer) do
    {1, _} =
      Repo.update_all(from(w in Workload, where: w.id == ^workload_id), set: [answer: answer])

    :ok
  end

  @doc """
  The newest run of each ticket of the repositories `watched`, with the columns a list of tickets
  shows and how many runs the ticket has, the most recently begun tickets first, at most `limit`.
  """
  @spec latest_run_of_each_ticket([String.t()], pos_integer()) :: [map()]
  def latest_run_of_each_ticket(watched, limit) do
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
              type(^ControlPlane.WorkloadKind.fields(), {:array, :string}),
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
  end

  @doc "The runs waiting for an executor, in the order a claim takes them."
  @spec waiting_in_claim_order() :: [%Workload{}]
  def waiting_in_claim_order do
    Repo.all(
      from w in Workload,
        left_join: l in ControlPlane.WorkloadLease,
        on: l.workload_id == w.id and l.active,
        where: w.state == "queued" and is_nil(l.workload_id),
        order_by: [
          asc_nulls_last: w.pin_position,
          asc: w.due_at,
          asc: w.inserted_at,
          asc: w.ticket_number,
          asc: w.id
        ]
    )
  end

  @doc """
  The runs in `states` that were last touched before `before` and are held by no executor, the
  oldest first. An executor on a developer's machine goes on holding its run across a restart of
  the control plane: its lease lapsing is what loses it.
  """
  @spec unheld_in(list(), DateTime.t()) :: [%Workload{}]
  def unheld_in(states, before) do
    Repo.all(
      from w in Workload,
        where: w.state in ^states and w.updated_at < ^before,
        where:
          w.id not in subquery(
            from l in ControlPlane.WorkloadLease, where: l.active, select: l.workload_id
          ),
        order_by: [w.inserted_at, w.id]
    )
  end
end
