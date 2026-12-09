defmodule ControlPlane.Jobs.RaiseAlerts do
  @moduledoc "Tell a person of each alert that is true, once for each condition and day, where a repository has been named for notices."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 600]

  @impl Oban.Worker
  def perform(_job) do
    case ControlPlane.Alerts.Notice.raise_true() do
      {:error, message} -> {:error, message}
      _ -> :ok
    end
  end
end
