defmodule ControlPlane.Stalled do
  @moduledoc """
  Whether a ticket that is under way has stopped moving, and what it is waiting for.

  A ticket is stalled when its next step is waiting and nothing has happened to it for a stated
  time (an hour unless `HEPH_STALLED_MINUTES` says otherwise): no event of any of its workloads,
  no workload made, claimed, finished or settled, no change of its pull request, and no approval.
  The label that says a ticket is running is set when its work starts and stays until it is
  settled, so a ticket whose work is waiting looks healthy from the label alone; this is what
  says it is not.

  What it waits for is told where the control plane can tell:

    * `no_worker`: no worker of the ticket's approver has been in touch lately (a claim matches a
      worker's login to the workload's approver), so nothing can claim it;
    * `disk`: every worker of the approver has said it refuses claims for want of disk, with the
      figures it gave;
    * `held`: something holds the queued work back (the limit on open tickets, a blocker, an
      overlap of paths), as the board's own reason says;
    * `worker`: workers are there and none has claimed it;
    * `check`: its change is pushed and its pull request's checks have not finished;
    * `pull_request`: its change is pushed and no pull request is recorded.

  A ticket that needs a person (a question, a failed run, a hand-over, a verdict) is not stalled:
  it is waiting on them, which the board already says. One whose pull request has merged or
  closed, or that is settled, is not under way.
  """

  alias ControlPlane.{Config, DeviceToken, DeviceTokens}

  @default_minutes 60

  # The states of a run that has ended well and left the next step to something else.
  @after_the_run ~w(completed pushed opening)

  @type finding :: %{since: DateTime.t(), waiting_for: String.t(), text: String.t()}

  @doc "How long a ticket may wait with nothing happening before it is stalled, in minutes."
  @spec after_minutes() :: pos_integer()
  def after_minutes, do: Config.get(:stalled, :after_minutes, @default_minutes)

  @doc """
  The finding for one ticket, or nil when it is not stalled. `ticket` carries what the board
  already holds of it: `needs`, `settled` (whether it was judged and closed), `waiting` (nil, or
  `%{since: ..., approved_by: ...}` for work waiting for a worker), `held` (why queued work is held
  back), `latest_state` (of its newest workload), `pull_request` (nil or its record), `approver`,
  `workers` (the device tokens of the approver's login) and `activity` (when something last
  happened to it, or nil when nothing is known).
  """
  @spec finding(map(), DateTime.t()) :: finding() | nil
  def finding(ticket, now \\ DateTime.utc_now()) do
    with true <- under_way?(ticket),
         {kind, text} <- waiting_for(ticket),
         %DateTime{} = since <- last_activity(ticket),
         true <- DateTime.diff(now, since) >= after_minutes() * 60 do
      %{since: since, waiting_for: kind, text: text}
    else
      _ -> nil
    end
  end

  defp under_way?(%{needs: nil, settled: false, pull_request: %{state: state}})
       when state in ["merged", "closed"],
       do: false

  defp under_way?(%{needs: nil, settled: false}), do: true
  defp under_way?(_), do: false

  # The latest of what happened and of the moment the work began to wait, so that a ticket
  # approved again, or one whose newest workload was only just made, is measured from then.
  defp last_activity(%{activity: activity, waiting: waiting}) do
    [activity, waiting && waiting[:since]]
    |> Enum.filter(&match?(%DateTime{}, &1))
    |> case do
      [] -> nil
      times -> Enum.max(times, DateTime)
    end
  end

  defp waiting_for(%{waiting: waiting} = ticket) when not is_nil(waiting) do
    case workers(ticket) do
      {:none, login} -> {"no_worker", "no worker is connected for #{login}"}
      {:refusing, worker} -> {"disk", refusing_text(worker)}
      :claiming when is_binary(ticket.held) -> {"held", ticket.held}
      :claiming -> {"worker", "a worker to claim it"}
    end
  end

  defp waiting_for(%{latest_state: state, pull_request: pull}) when state in @after_the_run do
    case pull do
      nil when state in ["pushed", "opening"] ->
        {"pull_request", "its pull request to be opened"}

      %{state: "open", checks: checks} when checks in ["pending", "none"] ->
        {"check", "a check on its pull request to finish"}

      _ ->
        nil
    end
  end

  defp waiting_for(_), do: nil

  # Whether a worker could take the work: one of the approver's workers that has been in touch
  # lately and is not refusing claims for disk. A worker that refuses says so once and then says
  # nothing, so it is told apart before the ones that have gone quiet.
  defp workers(%{waiting: %{approved_by: login}, workers: workers}) when is_binary(login) do
    claiming = Enum.filter(workers, &(DeviceTokens.recently_seen?(&1) and not &1.disk_refusing))
    refusing = Enum.filter(workers, & &1.disk_refusing)

    cond do
      claiming != [] -> :claiming
      refusing != [] -> {:refusing, Enum.max_by(refusing, &(&1.disk_free_bytes || 0))}
      true -> {:none, login}
    end
  end

  # An approver the control plane does not know cannot be told apart from any other.
  defp workers(_), do: :claiming

  defp refusing_text(%DeviceToken{disk_free_bytes: free, disk_floor_bytes: floor}),
    do:
      "no worker is claiming: free disk is #{gigabytes(free)} GB, the floor is #{gigabytes(floor)} GB"

  @doc "Bytes as gigabytes of a thousand million, to one place and none when it is whole: 4.1, 5."
  @spec gigabytes(non_neg_integer() | nil) :: String.t()
  def gigabytes(bytes) do
    tenths = round((bytes || 0) / 100_000_000)

    if rem(tenths, 10) == 0,
      do: Integer.to_string(div(tenths, 10)),
      else: "#{div(tenths, 10)}.#{rem(tenths, 10)}"
  end
end
