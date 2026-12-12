defmodule ControlPlane.Soak do
  @moduledoc """
  What a stretch of unattended running shows about running work in parallel.

  Parallel runs share processes, a database, a disk, branches and a network, and each of those
  has caused an outage. The report reads what the control plane kept over a window and counts
  what went wrong in three ways: a **collision**, a run that failed over something it shares with
  another (a branch that moved, a database or a workspace that already existed, a disk that was
  full); a **loss**, a run that was lost (its executor, or the control plane, stopped) or had to be
  put back; and an **intervention**, a person who had to step in (a cancel, a move in the queue,
  a ticket started again, a sitting in a run's container after it ended). Parallelism is raised only after a window of a day, in which the
  configured number of slots were really in use at once, passes with none of them.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, WorkloadLease, Workloads}

  @day 24 * 3600

  # What a run's reason says when it collided over what it shares.
  @collisions [
    ~r/non-fast-forward/i,
    ~r/already exists/i,
    ~r/never reused/i,
    ~r/no space left/i,
    ~r/address already in use/i,
    ~r/could not obtain lock|lock_not_available|deadlock/i,
    ~r/too many connections/i
  ]

  # What it says when it was lost.
  @losses [
    ~r/executor was lost/i,
    ~r/control plane stopped/i,
    ~r/run was lost/i
  ]

  @doc "Whether a run's reason says it collided over what runs share."
  @spec collided?(String.t() | nil) :: boolean()
  def collided?(reason), do: matches?(reason, @collisions)

  @doc "Whether a run's reason says it was lost."
  @spec lost?(String.t() | nil) :: boolean()
  def lost?(reason), do: matches?(reason, @losses)

  @doc """
  The report for the runs that started in `[from, to)`, for a test of `slots` slots at once.
  `passes` only when the window is a day, at least `slots` runs were under way at once, and there
  was no collision, loss or intervention.
  """
  @spec report(DateTime.t(), DateTime.t(), pos_integer()) :: map()
  def report(%DateTime{} = from, %DateTime{} = to, slots) do
    counts = state_counts(from, to)
    runs = counts |> Map.values() |> Enum.sum()
    completed = Map.get(counts, "completed", 0)
    window = DateTime.diff(to, from, :second)

    ended_badly = ended_badly(from, to)
    collisions = for w <- ended_badly, matches?(w.reason, @collisions), do: found(w)
    lost = for w <- ended_badly, matches?(w.reason, @losses), do: found(w)
    losses = lost ++ put_back(from, to)

    interventions = interventions(from, to)
    most = most_at_once(from, to)

    # What stands in the way of passing: each reason that holds, in the order of the checks.
    why =
      for {true, reason} <- [
            {window < @day, "the window is #{div(window, 3600)} hours, not a day"},
            {runs == 0, "no run was made in it"},
            {runs != 0 and most < slots, "at most #{most} ran at once, not #{slots}"},
            {runs != 0 and completed * 2 < runs, "only #{completed} of #{runs} runs ended well"},
            {collisions != [], "#{length(collisions)} runs collided over what they share"},
            {losses != [], "#{length(losses)} runs were lost or put back"},
            {interventions != [], "a person stepped in #{length(interventions)} times"}
          ],
          do: reason

    %{
      from: from,
      to: to,
      window_hours: div(window, 3600),
      slots: slots,
      runs: runs,
      most_at_once: most,
      collisions: collisions,
      losses: losses,
      interventions: interventions,
      why: why,
      passes: why == []
    }
  end

  defp state_counts(from, to) do
    from(w in Workloads.started_between(from, to), group_by: w.state, select: {w.state, count()})
    |> Repo.all()
    |> Map.new()
  end

  defp ended_badly(from, to) do
    Repo.all(
      from w in Workloads.started_between(from, to),
        where: w.state in ^ControlPlane.WorkloadState.failed(),
        select: map(w, [:id, :reason, :ticket_number])
    )
  end

  defp matches?(nil, _patterns), do: false
  defp matches?(reason, patterns), do: Enum.any?(patterns, &Regex.match?(&1, reason))

  defp found(w), do: %{workload: w.id, ticket: w.ticket_number, reason: w.reason}

  # A run its executor lost and the control plane put back is a loss though it then finished.
  defp put_back(from, to) do
    Repo.all(
      from l in WorkloadLease,
        where:
          l.workload_id in subquery(from(w in Workloads.started_between(from, to), select: w.id)),
        where: l.requeues > 0,
        select: %{workload: l.workload_id, requeues: l.requeues}
    )
    |> Enum.map(&Map.put(&1, :reason, "put back #{&1.requeues} times"))
  end

  defp interventions(from, to) do
    cancelled =
      Repo.all(
        from w in Workloads.started_between(from, to),
          where: w.state == "cancelled" and ilike(w.reason, "%cancelled by%"),
          select: %{kind: "cancelled", workload: w.id, ticket: w.ticket_number}
      )

    resumed =
      Repo.all(
        from w in Workloads.started_between(from, to),
          where: w.local_resumes > 0,
          select: %{kind: "resumed", workload: w.id, ticket: w.ticket_number}
      )

    moved =
      Repo.all(
        from m in ControlPlane.QueueMove,
          where: m.moved_at >= ^from and m.moved_at < ^to,
          select: %{kind: "moved", workload: m.workload_id, by: m.login}
      )

    # A person who sat in a run's container after it ended stepped in on that run: once, however
    # many times they sat.
    sat_in =
      Repo.all(
        from w in Workloads.started_between(from, to),
          where:
            w.id in subquery(
              from(s in ControlPlane.InteractiveSession, select: s.workload_id, distinct: true)
            ),
          select: %{kind: "interactive", workload: w.id, ticket: w.ticket_number}
      )

    cancelled ++ resumed ++ moved ++ sat_in
  end

  # The most runs that were under way at one moment: how many were really at once.
  defp most_at_once(from, to) do
    Repo.all(
      from w in Workloads.started_between(from, to),
        where: not is_nil(w.finished_at),
        select: {w.started_at, w.finished_at}
    )
    |> Enum.flat_map(fn {started, finished} ->
      [{DateTime.to_unix(started), 1}, {DateTime.to_unix(finished), -1}]
    end)
    # An end at the instant another starts is before it: they did not overlap.
    |> Enum.sort()
    |> Enum.reduce({0, 0}, fn {_at, change}, {now, most} ->
      now = now + change
      {now, max(now, most)}
    end)
    |> elem(1)
  end
end
