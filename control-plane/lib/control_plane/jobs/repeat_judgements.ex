defmodule ControlPlane.Jobs.RepeatJudgements do
  @moduledoc "Ask again, within the bounds, some of the judgements of the repositories a person named, to measure how often a judge repeats itself."

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 3000]

  @impl Oban.Worker
  def perform(_job) do
    ControlPlane.CalibrationRepeats.run()
    :ok
  end
end
