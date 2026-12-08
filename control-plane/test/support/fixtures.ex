defmodule ControlPlane.Fixtures do
  @moduledoc """
  Workloads and events as the contracts write them: the workload is the
  contract's own valid case, and an event is the Protobuf JSON mapping, with its
  sequence as a string.
  """

  @workload_case Path.expand(
                   "../../../cases/runtime/Workload/valid/claude-code-subscription.json",
                   __DIR__
                 )

  @doc "The contract's valid workload, with an id of its own unless one is given."
  def workload(id \\ Ecto.UUID.generate()) do
    @workload_case |> File.read!() |> Jason.decode!() |> Map.put("id", id)
  end

  @doc """
  Make the contract's valid workload with `extra` merged over it, under the Athenaeum release
  `v1`, and read it back as it is kept.
  """
  def made_workload(extra \\ %{}) do
    {:ok, record} =
      workload()
      |> Map.merge(extra)
      |> ControlPlane.Workloads.create(athenaeum_ref: "v1")

    ControlPlane.Workloads.get(record.id)
  end

  @doc "Set the settle configuration; the data case puts back what a test found."
  def configure_settle(settings), do: Application.put_env(:control_plane, :settle, settings)

  @doc """
  Put the workload in the hands of the executor of a device token: an active lease that has not
  run out, as a claim leaves one. A person's cancel of it is then answered by asking the
  executor to stop, not by ending it.
  """
  def hold(workload_id, token_id) do
    ControlPlane.Repo.insert!(%ControlPlane.WorkloadLease{
      workload_id: workload_id,
      token_id: token_id,
      active: true,
      expires_at: DateTime.add(DateTime.utc_now(), 3600, :second)
    })
  end

  @base ~U[2026-11-18 07:00:00Z]

  @doc "An event of the workload, the given number in its stream, of the given kind."
  def event(workload_id, sequence, kind, time \\ nil) do
    time = time || DateTime.add(@base, sequence, :second)

    Map.merge(
      %{
        "workloadId" => workload_id,
        "sequence" => Integer.to_string(sequence),
        "time" => DateTime.to_iso8601(time)
      },
      kind
    )
  end

  def started, do: %{"started" => %{"executorVersion" => "0.0.0"}}

  def workspace_ready,
    do: %{"workspaceReady" => %{"path" => "/work/w", "commit" => String.duplicate("a", 40)}}

  def agent_message(text \\ "hello"), do: %{"agentMessage" => %{"text" => text}}
  def gate_started(name \\ "format"), do: %{"gateStarted" => %{"name" => name}}

  def gate_finished(name \\ "format"),
    do: %{"gateFinished" => %{"name" => name, "result" => %{"outcome" => "passed"}}}

  def finished(outcome \\ "OUTCOME_COMPLETED", reason \\ ""),
    do: %{"finished" => %{"outcome" => outcome, "reason" => reason}}

  @doc """
  The settings of the API for a test: one allowed person, the stand-in GitHub for the login, and
  a secret to sign sessions with.
  """
  def api_settings(secret, person) do
    ControlPlane.Api.Settings.build!(
      secret_key_base: secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: [person],
      github: ControlPlane.StandInGitHubLogin,
      session_ttl: 3600
    )
  end
end
