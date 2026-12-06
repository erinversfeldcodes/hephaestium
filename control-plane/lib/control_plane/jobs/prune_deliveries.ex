defmodule ControlPlane.Jobs.PruneDeliveries do
  @moduledoc "Forget the ids of deliveries older than a week, which a host will not send again, and the events of the trace older than ninety days."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 3000]

  @impl Oban.Worker
  def perform(_job) do
    now = DateTime.utc_now()
    ControlPlane.Webhooks.prune(now)
    ControlPlane.TraceEvents.prune(DateTime.add(now, -90 * 86_400, :second))
    :ok
  end
end
