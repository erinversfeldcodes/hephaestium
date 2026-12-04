defmodule ControlPlane.Jobs.RaiseSloNotice do
  @moduledoc "Tell a person of a budget that is burnt, once for each budget and window, where a repository has been named for it."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 3000]

  @impl Oban.Worker
  def perform(_job) do
    case ControlPlane.Slo.Notice.raise_burnt() do
      {:error, message} -> {:error, message}
      _ -> :ok
    end
  end
end
