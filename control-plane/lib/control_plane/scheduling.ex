defmodule ControlPlane.Scheduling do
  @moduledoc """
  The order runs are given in, which never-started tickets may begin, and the slot kept for
  work on open pull requests.

  A run is due at the time it was queued plus its kind's patience, later by each failure of its
  ticket in a row and sooner by each ticket it blocks. Runs are given earliest due first, a
  pinned one before any, and waiting is what makes a run due, so none starves.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{DeviceToken, ExecutorLink, Repo, Workload, WorkloadKind, Workloads, Config}

  # Chosen and not measured; each wait and idle slot is recorded so that they can be.
  @patience %{
    "review" => 60,
    "revision" => 15 * 60,
    "completeness" => 30 * 60,
    "gap" => 30 * 60,
    "implementation" => 4 * 3600
  }
  @multiplier 1.5

  # The states in which a run is being worked.
  @running ControlPlane.WorkloadState.running()
  @pull_request_work ["review", "revision"]

  @doc "When a run of a kind queued at `queued_at` is due."
  @spec due(DateTime.t(), String.t(), non_neg_integer(), non_neg_integer()) :: DateTime.t()
  def due(queued_at, kind, failures, unblocked),
    do:
      DateTime.add(
        queued_at,
        div(Map.fetch!(@patience, kind) * (1 + failures), 1 + unblocked),
        :second
      )

  @doc "How many tickets may be open for new ones to start, with this many connected slots."
  @spec limit(non_neg_integer()) :: non_neg_integer()
  def limit(slots), do: ceil(multiplier() * slots)

  @doc "The multiple of the connected slots that tickets may be open to."
  @spec multiplier() :: number()
  def multiplier, do: Config.get(:schedule, :multiplier, @multiplier)

  @doc """
  The slots of the workers connected now, with that of the one asking, which is connected
  whether or not it has been noted yet.
  """
  @spec slots(%DeviceToken{} | nil) :: non_neg_integer()
  def slots(claimer \\ nil) do
    since = DateTime.add(DateTime.utc_now(), -ExecutorLink.connected_for_ms(), :millisecond)

    others =
      from t in DeviceToken, where: is_nil(t.revoked_at) and t.last_seen_at >= ^since

    {others, own} =
      case claimer do
        nil -> {others, 0}
        %{id: id} -> {where(others, [t], t.id != ^id), Repo.get!(DeviceToken, id).slots}
      end

    own + (Repo.aggregate(others, :sum, :slots) || 0)
  end

  @doc """
  The tickets that count against the limit: those that have started and are not known to have
  closed, of the repositories watched. Whether the settle pass is done with a run says nothing
  of this: a ticket whose failure was told still waits on a person.
  """
  @spec open_tickets() :: MapSet.t({String.t(), integer()})
  def open_tickets do
    watched = ControlPlane.Intake.repositories()
    of_those = if watched == [], do: true, else: dynamic([w: w], w.repository in ^watched)

    from(w in Workload,
      as: :w,
      where: is_nil(w.ticket_closed_at),
      where: ^of_those,
      where:
        exists(
          from s in Workload,
            where:
              s.repository == parent_as(:w).repository and
                s.ticket_number == parent_as(:w).ticket_number and not is_nil(s.claimed_at)
        ),
      distinct: true,
      select: {w.repository, w.ticket_number}
    )
    |> Repo.all()
    |> MapSet.new()
  end

  @doc """
  What a claim may not give now, as a condition on a query whose workload has the binding `:w`,
  for a claimer with these slots. Called under the claim lock, so that what it counts does not
  change before the claim is made.
  """
  @spec eligible(non_neg_integer()) :: Ecto.Query.dynamic_expr()
  def eligible(slots) do
    open = open_tickets()
    at_limit? = MapSet.size(open) >= limit(slots)
    reserved? = reserved?(slots)

    within_limit =
      if at_limit?, do: may_start_over_limit(open), else: dynamic(true)

    kept =
      if reserved?,
        do:
          dynamic(
            [w: w],
            on_pull_request?(w.workload)
          ),
        else: dynamic(true)

    dynamic(^within_limit and ^kept and ^path_free())
  end

  @doc """
  What running tickets hold, as one entry for each that names paths it may change: its repository,
  its number and the patterns. A ticket that names none holds nothing, and neither does work that
  changes nothing (a review, a judgement, a step of questioning). What is leased or claimed is
  running; what only waits holds nothing.
  """
  @spec path_holds() :: [%{repository: String.t(), ticket: integer(), paths: [String.t()]}]
  def path_holds do
    from(w in Workload,
      as: :w,
      where: w.state in ^@running and change_run?(w.workload),
      where: ^names_paths(),
      select: %{
        repository: w.repository,
        ticket: w.ticket_number,
        paths: fragment("?->'ticket'->'changePaths'", w.workload)
      }
    )
    |> Repo.all()
    |> Enum.uniq()
  end

  # A workload whose ticket names the paths it may change.
  defp names_paths do
    dynamic(
      [w: w],
      fragment(
        "jsonb_typeof(?->'ticket'->'changePaths') = 'array' AND jsonb_array_length(?->'ticket'->'changePaths') > 0",
        w.workload,
        w.workload
      )
    )
  end

  # The queued runs of a change that a running ticket holds a path against, read here and not in
  # the query because the rule that compares two lists is not SQL. Called under the claim lock.
  defp path_free do
    case path_blocked(path_holds()) do
      [] -> dynamic(true)
      blocked -> dynamic([w: w], w.id not in ^Enum.map(blocked, & &1.id))
    end
  end

  defp path_blocked([]), do: []

  defp path_blocked(holds) do
    repositories = holds |> Enum.map(& &1.repository) |> Enum.uniq()

    from(w in Workload,
      as: :w,
      where: w.state == "queued" and w.repository in ^repositories and change_run?(w.workload),
      where: ^names_paths(),
      select: %{
        id: w.id,
        repository: w.repository,
        ticket: w.ticket_number,
        paths: fragment("?->'ticket'->'changePaths'", w.workload)
      }
    )
    |> Repo.all()
    |> Enum.filter(&holder(&1, holds))
  end

  # The ticket that holds a path against this run, with the two patterns that collide: the holder's
  # and the run's own. The lowest-numbered holder is named, so that the same state says the same.
  defp holder(%{repository: repository, ticket: ticket, paths: paths}, holds) do
    holds
    |> Enum.filter(&(&1.repository == repository and &1.ticket != ticket))
    |> Enum.sort_by(& &1.ticket)
    |> Enum.find_value(fn hold ->
      case ControlPlane.PathOverlap.collision(hold.paths, paths) do
        nil -> nil
        {held, wanted} -> %{ticket: hold.ticket, holds: held, wants: wanted}
      end
    end)
  end

  # Why a queued run of a change waits on another ticket's paths, or nil.
  defp path_reason(workload, holds) do
    paths = get_in(workload.workload, ["ticket", "changePaths"])

    if WorkloadKind.of(workload.workload) in ["implementation", "revision"] and is_list(paths) and
         paths != [] do
      case holder(
             %{repository: workload.repository, ticket: workload.ticket_number, paths: paths},
             holds
           ) do
        nil ->
          nil

        %{ticket: ticket, holds: held, wants: wanted} ->
          "waits for ##{ticket}, which is running and may change #{held}; this ticket may change #{wanted}, which could be the same files"
      end
    end
  end

  # Only a ticket that has never started is held at the limit, and not one a person moved
  # earlier or one an open ticket is stuck without.
  defp may_start_over_limit(open) do
    numbers = open |> Enum.map(fn {repository, number} -> "#{repository}##{number}" end)

    dynamic(
      [w: w],
      review?(w.workload) or
        revision?(w.workload) or
        completeness?(w.workload) or
        gap?(w.workload) or
        w.exempt_from_limit or
        exists(
          from s in Workload,
            where:
              s.repository == parent_as(:w).repository and
                s.ticket_number == parent_as(:w).ticket_number and not is_nil(s.claimed_at)
        ) or
        exists(
          from b in ControlPlane.TicketBlock,
            where:
              b.repository == parent_as(:w).repository and
                b.blocker == parent_as(:w).ticket_number and
                fragment("? || '#' || ?::text", b.repository, b.blocked) in ^numbers,
            select: 1
        )
    )
  end

  # While a pull request is open and the fleet has two slots or more, one is kept for work on
  # pull requests: a new run of any other kind is given only while another slot would be left
  # for it. Counting what runs now says all the rest: a slot already on such work is the one,
  # the next to come free takes over from one whose worker was lost, and with no pull request
  # open nothing is kept.
  defp reserved?(slots) when slots < 2, do: false

  defp reserved?(slots) do
    other =
      Repo.aggregate(
        from(w in Workload,
          where:
            w.state in ^@running and not review?(w.workload) and
              not revision?(w.workload)
        ),
        :count
      )

    pull_request_open?() and other + 1 > slots - 1
  end

  # A pull request of a ticket still open that is not known to have merged or closed.
  defp pull_request_open? do
    Repo.exists?(
      from w in Workload,
        as: :w,
        where:
          is_nil(w.ticket_closed_at) and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        where:
          not exists(
            from p in ControlPlane.PullRequest,
              where:
                p.state in ["merged", "closed"] and
                  p.url == fragment("?->'pullRequest'->>'url'", parent_as(:w).record),
              select: 1
          )
    )
  end

  @doc "Whether a run of this kind is work on a pull request, which the reviewing slot takes."
  @spec pull_request_work?(map()) :: boolean()
  def pull_request_work?(request), do: WorkloadKind.of(request) in @pull_request_work

  @doc """
  What decides whether a run is held, read once: the slots, the open tickets and whether a slot is
  kept for pull requests. Many runs are asked about against one of these.
  """
  @spec context() :: %{
          slots: non_neg_integer(),
          open: MapSet.t(),
          reserved?: boolean(),
          holds: [map()]
        }
  def context do
    slots = slots()
    %{slots: slots, open: open_tickets(), reserved?: reserved?(slots), holds: path_holds()}
  end

  @doc "Why a queued run is not being given although it is its turn, or nil when nothing holds it."
  @spec held(%Workload{}, map()) :: String.t() | nil
  def held(workload, context \\ nil)

  def held(%Workload{state: "queued"} = workload, nil), do: held(workload, context())

  def held(%Workload{state: "queued"} = workload, %{slots: slots, open: open} = context) do
    cond do
      not Repo.exists?(
        from(w in Workload,
          as: :w,
          where: w.id == ^workload.id,
          where: ^Workloads.branch_free()
        )
      ) ->
        "another run of the ticket is under way"

      reason = path_reason(workload, context.holds) ->
        reason

      MapSet.size(open) >= limit(slots) and
          not Repo.exists?(
            from(w in Workload,
              as: :w,
              where: w.id == ^workload.id,
              where: ^may_start_over_limit(open)
            )
          ) ->
        "held at the limit: open #{MapSet.size(open)}/#{limit(slots)}"

      not pull_request_work?(workload.workload) and context.reserved? ->
        "the last free slot is kept for work on pull requests"

      true ->
        nil
    end
  end

  def held(_, _), do: nil

  @doc "Record which tickets block this one, as the tracker now says."
  @spec blocks(String.t(), integer(), [integer()]) :: :ok
  def blocks(repository, blocked, blockers) do
    Repo.delete_all(
      from b in ControlPlane.TicketBlock,
        where: b.repository == ^repository and b.blocked == ^blocked
    )

    rows =
      for n <- Enum.uniq(blockers), do: %{repository: repository, blocked: blocked, blocker: n}

    Repo.insert_all(ControlPlane.TicketBlock, rows, on_conflict: :nothing)
    :ok
  end

  @doc "A ticket that closed blocks nothing and waits for nothing."
  @spec closed(String.t(), integer()) :: :ok
  def closed(repository, number) do
    Repo.delete_all(
      from b in ControlPlane.TicketBlock,
        where: b.repository == ^repository and (b.blocked == ^number or b.blocker == ^number)
    )

    recalculate(repository)
  end

  @doc """
  When each waiting run of the repository is due, from what is known now. The same failures and
  blocks give the same time, and where a person pinned a run is never written.
  """
  @spec recalculate(String.t()) :: :ok
  def recalculate(repository) do
    blocking = blocked_counts(repository)

    for workload <-
          Repo.all(
            from w in Workload,
              where:
                w.repository == ^repository and w.state == "queued" and is_nil(w.pin_position),
              select: map(w, [:id, :repository, :ticket_number, :workload, :inserted_at, :due_at])
          ),
        due = due_with(workload, Map.get(blocking, workload.ticket_number, 0)),
        DateTime.compare(due, workload.due_at) != :eq do
      Repo.update_all(from(w in Workload, where: w.id == ^workload.id), set: [due_at: due])
    end

    :ok
  end

  # How many open tickets each ticket of the repository blocks, in one read.
  defp blocked_counts(repository) do
    from(b in ControlPlane.TicketBlock,
      where: b.repository == ^repository,
      group_by: b.blocker,
      select: {b.blocker, count()}
    )
    |> Repo.all()
    |> Map.new()
  end

  @doc "When a run made now, or already made, is due."
  @spec due_of(map()) :: DateTime.t()
  def due_of(workload), do: due_with(workload, unblocked(workload))

  defp due_with(workload, unblocked) do
    due(workload.inserted_at, WorkloadKind.of(workload.workload), failures(workload), unblocked)
  end

  # How many of the ticket's latest runs of a change, before this one, failed in a row.
  defp failures(%{repository: repository, ticket_number: number, inserted_at: before, id: id}) do
    from(w in Workload,
      where:
        w.repository == ^repository and w.ticket_number == ^number and w.id != ^id and
          w.inserted_at <= ^before and w.state != "queued" and
          change_run?(w.workload),
      order_by: [desc: w.inserted_at, desc: w.id],
      limit: 20,
      select: w.state
    )
    |> Repo.all()
    |> Enum.take_while(&(&1 in ControlPlane.WorkloadState.failed()))
    |> length()
  end

  defp unblocked(%{repository: repository, ticket_number: number}) do
    Repo.aggregate(
      from(b in ControlPlane.TicketBlock,
        where: b.repository == ^repository and b.blocker == ^number
      ),
      :count,
      :blocked
    )
  end
end
