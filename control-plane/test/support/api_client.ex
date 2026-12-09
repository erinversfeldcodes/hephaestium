defmodule ControlPlane.ApiClient do
  @moduledoc """
  Requests to the API router as a person who has signed in, for the tests that go through it.
  """

  import Plug.Conn
  import Plug.Test

  alias ControlPlane.Api.{Csrf, Router, Session}

  @doc "The body of an answer, decoded."
  @spec json(Plug.Conn.t()) :: term()
  def json(conn), do: Jason.decode!(conn.resp_body)

  @doc """
  A request with a JSON body, made as `person` with the session and the CSRF token a browser
  sends. `session: false` sends neither, and `csrf: false` sends the session without the token.
  """
  @spec request(atom(), String.t(), map() | nil, Keyword.t(), struct(), String.t()) ::
          Plug.Conn.t()
  def request(method, path, body, opts, settings, person) do
    conn =
      conn(method, path, body && Jason.encode!(body))
      |> put_req_header("content-type", "application/json")

    cookies =
      conn(:get, "/")
      |> Session.start(person, settings, "token")
      |> then(fn c -> for {name, %{value: value}} <- c.resp_cookies, do: "#{name}=#{value}" end)
      |> Enum.join("; ")

    conn =
      cond do
        opts[:session] == false ->
          conn

        opts[:csrf] == false ->
          put_req_header(conn, "cookie", cookies)

        true ->
          conn
          |> put_req_header("cookie", cookies)
          |> put_req_header("x-csrf-token", Csrf.token(settings, person))
      end

    Router.call(conn, Router.init(settings: settings))
  end

  @doc "A GET made with the session cookie of `login`."
  @spec get_as(String.t(), struct(), String.t()) :: Plug.Conn.t()
  def get_as(path, settings, login \\ "octocat") do
    conn(:get, path)
    |> put_req_header("cookie", "heph_session=" <> Session.token(login, settings, []))
    |> Router.call(Router.init(settings: settings))
  end
end
