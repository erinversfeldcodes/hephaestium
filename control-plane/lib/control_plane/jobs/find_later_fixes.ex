defmodule ControlPlane.Jobs.FindLaterFixes do
  @moduledoc """
  Once an hour, read the default branch's recent commits and the repositories' bug tickets for
  the reverts, bug tickets and person's fixes that came after a change a run delivered.
  """

  use Oban.Worker, queue: :intake, max_attempts: 1, unique: [period: 300]

  require Logger

  @impl Oban.Worker
  def perform(job) do
    # A job may name the time it reads from, so that a test can say which commits are recent.
    now =
      with %{"now" => text} <- job.args,
           {:ok, at, _} <- DateTime.from_iso8601(text) do
        at
      else
        _ -> DateTime.utc_now()
      end

    for {repository, {:error, message}} <-
          ControlPlane.LaterFixes.detect(ControlPlane.LaterFixes.enabled(), now) do
      Logger.warning("could not look for later fixes in #{repository}: #{message}")
    end

    :ok
  end
end
