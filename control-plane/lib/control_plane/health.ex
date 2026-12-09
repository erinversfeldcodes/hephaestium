defmodule ControlPlane.Health do
  @moduledoc """
  Whether the control plane can do its work, which is to say whether the database answers.
  Everything it keeps, and every job it runs, is in the database, so a control plane that
  cannot reach it is not healthy however well the process itself is.
  """

  # Longer than a healthy answer takes, shorter than a platform's own check gives up.
  @timeout 2_000

  @doc "`:ok` when the database answers a query, otherwise the reason it did not."
  @spec check(module()) :: :ok | {:error, String.t()}
  def check(repo \\ ControlPlane.Repo) do
    case repo.query("select 1", [], timeout: @timeout, queue_target: @timeout) do
      {:ok, _} -> :ok
      {:error, error} -> down(error)
    end
  rescue
    _ -> down()
  catch
    :exit, _ -> down()
  end

  defp down(error \\ nil) do
    if error && ControlPlane.Backpressure.quota_refused?(error),
      do: {:error, "the database refused: its account or project is over its quota"},
      else: {:error, "the database did not answer"}
  end
end
