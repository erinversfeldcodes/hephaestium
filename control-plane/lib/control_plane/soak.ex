defmodule ControlPlane.Soak do
  @moduledoc """
  What a stretch of unattended running shows about running work in parallel.

  Parallel runs share processes, a database, a disk, branches and a network, and each of those
  has caused an outage. The report reads what the control plane kept over a window and counts
  what went wrong in three ways: a **collision**, a run that failed over something it shares with
  another (a branch that moved, a database or a workspace that already existed, a disk that was
  full); a **loss**, a run that was lost (its executor, or the control plane, stopped) or had to be
  put back; and an **intervention**, a person who had to step in (a cancel, a move in the queue,
  a ticket started again). Parallelism is raised only after a window of a day, in which the
  configured number of slots were really in use at once, passes with none of them.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, Workload, WorkloadLease}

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

  @doc """
  The report for the runs that started in `[from, to)`, for a test of `slots` slots at once.
  `passes` only when the window is a day, at least `slots` runs were under way at once, and there
  was no collision, loss or intervention.
  """
  @spec report(DateTime.t(), DateTime.t(), pos_integer()) :: map()
  def report(%DateTime{} = from, %DateTime{} = to, slots) do
    workloads =
      Repo.all(
        from w in Workload,
          where: not is_nil(w.started_at) and w.started_at >= ^from and w.started_at < ^to,
          select:
            map(w, [
              :id,
              :state,
              :reason,
              :ticket_number,
              :started_at,
              :finished_at,
              :local_resumes
            ])
      )

    window = DateTime.diff(to, from, :second)

    ended_badly = Enum.filter(workloads, &(&1.state in ControlPlane.WorkloadState.failed()))
    collisions = for w <- ended_badly, matches?(w.reason, @collisions), do: found(w)
    lost = for w <- ended_badly, matches?(w.reason, @losses), do: found(w)
    completed = Enum.count(workloads, &(&1.state == "completed"))
    put_back = put_back(workloads)
    losses = lost ++ put_back

    interventions = interventions(workloads, from, to)
    most = most_at_once(workloads)

    # What stands in the way of passing: each reason that holds, in the order of the checks.
    why =
      for {true, reason} <- [
            {window < @day, "the window is #{div(window, 3600)} hours, not a day"},
            {workloads == [], "no run was made in it"},
            {workloads != [] and most < slots, "at most #{most} ran at once, not #{slots}"},
            {workloads != [] and completed * 2 < length(workloads),
             "only #{completed} of #{length(workloads)} runs ended well"},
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
      runs: length(workloads),
      most_at_once: most,
      collisions: collisions,
      losses: losses,
      interventions: interventions,
      why: why,
      passes: why == []
    }
  end

  defp matches?(nil, _patterns), do: false
  defp matches?(reason, patterns), do: Enum.any?(patterns, &Regex.match?(&1, reason))

  defp found(w), do: %{workload: w.id, ticket: w.ticket_number, reason: w.reason}

  # A run its executor lost and the control plane put back is a loss though it then finished.
  defp put_back(workloads) do
    ids = Enum.map(workloads, & &1.id)

    Repo.all(
      from l in WorkloadLease,
        where: l.workload_id in ^ids and l.requeues > 0,
        select: %{workload: l.workload_id, requeues: l.requeues}
    )
    |> Enum.map(&Map.put(&1, :reason, "put back #{&1.requeues} times"))
  end

  defp interventions(workloads, from, to) do
    cancelled =
      for w <- workloads,
          w.state == "cancelled",
          matches?(w.reason, [~r/cancelled by/i]),
          do: %{kind: "cancelled", workload: w.id, ticket: w.ticket_number}

    resumed =
      for w <- workloads,
          w.local_resumes > 0,
          do: %{kind: "resumed", workload: w.id, ticket: w.ticket_number}

    moved =
      Repo.all(
        from m in "queue_moves",
          where: m.moved_at >= ^from and m.moved_at < ^to,
          select: %{workload: m.workload_id, login: m.login}
      )
      |> Enum.map(fn m ->
        %{kind: "moved", workload: Ecto.UUID.load!(m.workload), by: m.login}
      end)

    cancelled ++ resumed ++ moved
  end

  # The most runs that were under way at one moment: how many were really at once.
  defp most_at_once(workloads) do
    workloads
    |> Enum.filter(&(&1.started_at && &1.finished_at))
    |> Enum.flat_map(fn w ->
      [{DateTime.to_unix(w.started_at), 1}, {DateTime.to_unix(w.finished_at), -1}]
    end)
    # An end at the instant another starts is before it: they did not overlap.
    |> Enum.sort_by(fn {at, change} -> {at, change} end)
    |> Enum.reduce({0, 0}, fn {_at, change}, {now, most} ->
      now = now + change
      {now, max(now, most)}
    end)
    |> elem(1)
  end
end
