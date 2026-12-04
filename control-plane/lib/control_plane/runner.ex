defmodule ControlPlane.Runner do
  @moduledoc """
  Running workloads: putting one on the queue, stopping one that runs, and how the
  executor that runs them is configured.
  """

  alias ControlPlane.Jobs.RunWorkload

  @doc """
  Put a workload on the queue. However often it is asked, it is queued once.

  With the executor link on there is no job: the workload is already queued, and waits there
  for the executor of the person who approved it to claim it, so nothing here can start it on
  this machine.
  """
  @spec enqueue(Ecto.UUID.t(), DateTime.t() | nil) ::
          {:ok, Oban.Job.t() | :waiting_for_executor} | {:error, term()}
  def enqueue(workload_id, not_before \\ nil) do
    if ControlPlane.ExecutorLink.enabled?() do
      {:ok, :waiting_for_executor}
    else
      at = if not_before, do: [scheduled_at: not_before], else: []
      %{"workload_id" => workload_id} |> RunWorkload.new(at) |> Oban.insert()
    end
  end

  @doc """
  Tell a running workload's executor to stop. The executor stops what it started
  and says the workload ended cancelled, which the record keeps as it keeps
  anything the executor says.
  """
  @spec cancel(Ecto.UUID.t()) :: :ok | {:error, :not_running}
  def cancel(workload_id) do
    case Registry.lookup(ControlPlane.RunnerRegistry, workload_id) do
      [{pid, _}] ->
        send(pid, :cancel)
        :ok

      [] ->
        {:error, :not_running}
    end
  end

  @doc """
  Where each run keeps its files: the configured directory, else `hephaestium/runs` under
  `$XDG_STATE_HOME`, else under `~/.local/state`. Never the temp folder, which the system does
  not clean on a schedule a run can rely on and which nothing reads back.
  """
  @spec runs_dir() :: Path.t()
  def runs_dir do
    config(:runs_dir) || Path.join([state_home(), "hephaestium", "runs"])
  end

  @doc "The directory of one run: its workload, its checkout, its events and its record."
  @spec run_directory(%ControlPlane.Workload{}) :: Path.t()
  def run_directory(workload) do
    Path.join([
      runs_dir(),
      String.replace(workload.repository, "/", "-"),
      "#{workload.ticket_number}-#{workload.id}"
    ])
  end

  defp state_home do
    case System.get_env("XDG_STATE_HOME") do
      path when is_binary(path) and path != "" -> path
      _ -> Path.join([System.user_home!(), ".local", "state"])
    end
  end

  @doc false
  def config(key, default \\ nil),
    do: :control_plane |> Application.get_env(:runner, []) |> Keyword.get(key, default)
end
