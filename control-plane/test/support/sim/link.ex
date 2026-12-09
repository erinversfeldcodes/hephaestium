defmodule ControlPlane.Sim.Link do
  @moduledoc """
  The executor link as a simulated worker uses it: requests go through the API's router as plugs,
  with a device token, and are answered by the real routes, leases and ingestion. No socket is
  opened, so a run of many workers spends its time in the control plane and the database, not in
  a listener.
  """

  import Plug.Conn
  import Plug.Test

  alias ControlPlane.Api.{Router, Settings}

  @login "sim-person"

  @doc "The login every simulated worker's token belongs to: one person with several machines."
  def login, do: @login

  @doc "Build the router's options once; `ControlPlane.Sim` calls this when it starts."
  def start do
    settings =
      Settings.build!(
        secret_key_base: String.duplicate("s", 64),
        client_id: "id",
        client_secret: "secret",
        base_url: "https://heph.test",
        allowed_logins: [@login],
        github: ControlPlane.StandInGitHubLogin,
        session_ttl: 3600,
        poll_ms: 5
      )

    :persistent_term.put({__MODULE__, :options}, Router.init(settings: settings))
  end

  @doc "A request as a worker with `token` makes it. Returns `%{status:, body:}`."
  def request(token, path, body \\ nil) do
    conn =
      conn(:post, path, body && Jason.encode!(body))
      |> put_req_header("content-type", "application/json")
      |> put_req_header("authorization", "Bearer " <> token)
      |> Router.call(:persistent_term.get({__MODULE__, :options}))

    decoded =
      case conn.resp_body do
        "" ->
          nil

        text ->
          case Jason.decode(text) do
            {:ok, json} -> json
            _ -> text
          end
      end

    %{status: conn.status, body: decoded}
  end
end
