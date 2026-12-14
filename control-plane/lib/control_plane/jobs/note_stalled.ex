defmodule ControlPlane.Jobs.NoteStalled do
  @moduledoc "Tell a ticket that is waiting with nothing happening that it is stalled, once, and tell it when it moves again."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 300]

  @impl Oban.Worker
  def perform(_job) do
    ControlPlane.StalledNotes.run()
    :ok
  end
end
