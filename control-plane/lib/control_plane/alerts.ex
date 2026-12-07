defmodule ControlPlane.Alerts do
  @moduledoc """
  What is wrong with the control plane now, read from what it stores and what it can see of
  itself. Each alert is a condition that is true or not at a moment, with a runbook that says
  what it means, how to confirm it, what to do and how to know it is fixed.

  Six conditions are named and five are evaluated here:

    * `workers_absent`: work has waited in the queue for longer than the wait and no executor of
      the person who approved it has been there lately. A worker that refuses claims because its
      disk is under its floor says so (`POST /worker/disk`) and is named by the `disk` alert.
    * `pull_request_not_opened`: a branch was pushed and no pull request has been opened for it
      past the wait. A run's branch, and an epic's delivery to the default branch, wait in that
      state until the code host accepts the pull request; nothing else tells that it is not.
    * `database_quota`: the database refused for its account's or project's quota lately
      (`ControlPlane.Backpressure`). It can be told only once the database answers again.
    * `disk`: the disk the control plane's own runs write to has less free space than its floor,
      or a worker has said it refuses claims because its own disk is under its floor.
    * `runs_failing`: runs that change a ticket are failing past the delivery objective
      (`ControlPlane.Slo`). A person is told of it by the budget notice, not here.
    * `control_plane_down`: it cannot be seen from inside. It is probed from outside, by
      `scripts/check-control-plane.sh`, and is named here so that it has a runbook like the rest.
  """

  import Ecto.Query

  alias ControlPlane.{Backpressure, DeviceTokens, Disk, Repo, Slo, Workload, WorkloadLease}

  # How long approved work may wait with no executor of its approver before it is an alert. A
  # claim waits 25 seconds and an executor is counted as there for a little over that, so this
  # is a stretch in which a restarting worker is back. It is chosen, not measured.
  @absent_minutes 15

  # How long a pushed branch may wait for its pull request. A pass tries every few minutes, so a
  # branch still waiting after this has been refused over and over. It is chosen, not measured.
  @unopened_minutes 30

  @alerts %{
    "control_plane_down" => "Control plane down",
    "database_quota" => "Database over its quota",
    "disk" => "Disk without room",
    "workers_absent" => "Workers absent",
    "pull_request_not_opened" => "Pull request not opened",
    "runs_failing" => "Runs failing past their objective"
  }

  @doc "The keys of every alert, evaluated here or not."
  @spec keys() :: [String.t()]
  def keys, do: @alerts |> Map.keys() |> Enum.sort()

  @doc "The name a person reads for an alert."
  @spec name(String.t()) :: String.t()
  def name(key), do: Map.fetch!(@alerts, key)

  @doc "Where the runbook of an alert is, from the repository's root."
  @spec runbook(String.t()) :: String.t()
  def runbook(key), do: "docs/runbooks/#{String.replace(key, "_", "-")}.md"

  @doc """
  Whether a person is told of the alert by the notice of alerts. A burnt delivery budget is told
  by the budget notice, so that one condition is one ticket and not two.
  """
  @spec told_here?(String.t()) :: boolean()
  def told_here?(key), do: key not in ["runs_failing", "control_plane_down"]

  @doc "The alerts that are true at `now`, each with its key, name, runbook and what was seen."
  @spec evaluate(DateTime.t()) :: [map()]
  def evaluate(now \\ DateTime.utc_now()) do
    [
      {"workers_absent", workers_absent(now)},
      {"database_quota", database_quota(now)},
      {"disk", disk()},
      {"pull_request_not_opened", pull_request_not_opened(now)},
      {"runs_failing", runs_failing(now)}
    ]
    |> Enum.flat_map(fn
      {_key, nil} -> []
      {key, detail} -> [%{key: key, name: name(key), runbook: runbook(key), detail: detail}]
    end)
  end

  defp workers_absent(now) do
    since = DateTime.add(now, -@absent_minutes * 60, :second)

    waiting =
      Repo.all(
        from w in Workload,
          left_join: l in WorkloadLease,
          on: l.workload_id == w.id and l.active,
          where: w.state == "queued" and is_nil(l.workload_id) and w.inserted_at <= ^since,
          group_by: fragment("lower(?->'approval'->>'approvedBy')", w.workload),
          select: {fragment("lower(?->'approval'->>'approvedBy')", w.workload), count(w.id)}
      )

    absent =
      for {login, count} <- waiting,
          is_binary(login),
          not DeviceTokens.connected?(login, now),
          do: {login, count}

    case absent do
      [] ->
        nil

      absent ->
        total = absent |> Enum.map(&elem(&1, 1)) |> Enum.sum()

        "#{total} #{plural(total, "workload has", "workloads have")} waited more than #{@absent_minutes} minutes and no executor of #{Enum.map_join(absent, ", ", &elem(&1, 0))} has been there lately"
    end
  end

  defp pull_request_not_opened(now) do
    since = DateTime.add(now, -@unopened_minutes * 60, :second)

    waiting =
      Repo.all(
        from w in Workload,
          where: w.state in ["pushed", "opening"] and w.finished_at <= ^since,
          order_by: [w.finished_at, w.id],
          select: {w.repository, w.ticket_number}
      )

    case waiting do
      [] ->
        nil

      waiting ->
        names =
          Enum.map_join(waiting, ", ", fn {repository, number} -> "#{repository}##{number}" end)

        "#{plural(length(waiting), "a branch is", "branches are")} pushed and #{plural(length(waiting), "its", "their")} pull request has not been opened for more than #{@unopened_minutes} minutes: #{names}"
    end
  end

  defp database_quota(now) do
    case Backpressure.quota_refused_at(now) do
      nil -> nil
      at -> "the database refused for its quota at #{DateTime.to_iso8601(at)}"
    end
  end

  defp disk do
    own =
      case Disk.room() do
        {:low, free, minimum} -> ["#{free} MB free where the floor is #{minimum} MB"]
        :ok -> []
      end

    workers =
      for t <- DeviceTokens.refusing_for_disk() do
        "the worker #{t.name} of #{t.login} refuses claims with #{div(t.disk_free_bytes || 0, 1_000_000)} MB free where its floor is #{div(t.disk_floor_bytes || 0, 1_000_000)} MB"
      end

    case own ++ workers do
      [] -> nil
      said -> Enum.join(said, "; ")
    end
  end

  defp runs_failing(now) do
    days = Slo.objectives().window_days
    report = Slo.report(DateTime.add(now, -days * 86_400, :second), now)

    case Enum.find(Slo.burnt(report), &(&1.key == "delivery")) do
      nil -> nil
      indicator -> "#{indicator.name}: #{indicator.objective}"
    end
  end

  defp plural(1, one, _many), do: one
  defp plural(_, _one, many), do: many
end
