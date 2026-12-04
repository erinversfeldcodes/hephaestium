defmodule ControlPlane.Jobs.NoteAlive do
  @moduledoc "Mark that the control plane is running, so that a stretch with no marks is known to be one it was not."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 200]

  @impl Oban.Worker
  def perform(_job) do
    ControlPlane.LivenessBeat.note()
    :ok
  end
end
