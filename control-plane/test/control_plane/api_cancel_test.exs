defmodule ControlPlane.ApiCancelTest do
  @moduledoc """
  A person cancels a workload through the API: one that is queued ends cancelled at once, one an
  executor holds is asked to stop through its lease and ends cancelled when the executor says so,
  and one that has ended is left as it is. The code host is a stand-in `gh`.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Conn
  import Plug.Test

  alias ControlPlane.Api.{Csrf, Router, Session, Settings, UsedStates}
  alias ControlPlane.{DeviceTokens, Events, Fixtures, Leases, StandInGitHub, Workloads}

  @person "octocat"
  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @secret String.duplicate("k", 64)

  setup do
    start_supervised!(UsedStates)
    dir = Path.join(System.tmp_dir!(), "cp-cancel-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])
    Application.put_env(:control_plane, :executor_link, enabled: true, lease_seconds: 120)

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.delete_env(:control_plane, :executor_link)
      File.rm_rf(dir)
    end)

    {:ok, %{record: token_record, token: bearer}} = DeviceTokens.issue(@person, "laptop")
    %{gh: gh, token_record: token_record, bearer: bearer}
  end

  defp settings do
    Settings.build!(
      secret_key_base: @secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: [@person],
      github: ControlPlane.StandInGitHubLogin,
      session_ttl: 3600
    )
  end

  defp queued(number \\ 12) do
    {:ok, created} =
      Fixtures.workload()
      |> put_in(["ticket", "number"], number)
      |> put_in(["approval", "approvedBy"], @person)
      |> Workloads.create()

    created.id
  end

  defp cancel(id, opts \\ []) do
    conn = conn(:post, "/api/workloads/#{id}/cancel")

    conn =
      if Keyword.get(opts, :session, true) do
        cookies =
          conn(:get, "/")
          |> Session.start(@person, settings(), "token")
          |> then(fn c ->
            for {name, %{value: value}} <- c.resp_cookies, do: "#{name}=#{value}"
          end)
          |> Enum.join("; ")

        conn
        |> put_req_header("cookie", cookies)
        |> put_req_header("x-csrf-token", Csrf.token(settings(), @person))
      else
        conn
      end

    Router.call(conn, Router.init(settings: settings()))
  end

  defp worker(path, bearer) do
    conn(:post, path)
    |> put_req_header("authorization", "Bearer " <> bearer)
    |> Router.call(Router.init(settings: settings()))
  end

  defp state(id), do: Workloads.get(id)

  test "a queued workload ends cancelled, with the person's login as the reason" do
    id = queued()

    conn = cancel(id)

    assert conn.status == 200
    assert %{state: "cancelled", reason: "cancelled by octocat"} = state(id)
    assert %{"state" => "cancelled"} = Jason.decode!(conn.resp_body)
  end

  test "a workload cancelled while queued is never claimed afterwards", %{token_record: token} do
    id = queued()
    assert cancel(id).status == 200

    assert :none = Leases.claim(token)
    assert :already_claimed = Workloads.claim(id)
  end

  test "a workload an executor holds is asked to stop through its lease", ctx do
    id = queued()
    {:ok, _} = Leases.claim(ctx.token_record)

    conn = cancel(id)

    assert conn.status == 202
    refute state(id).state == "cancelled"

    heartbeat = worker("/worker/workloads/#{id}/heartbeat", ctx.bearer)
    assert heartbeat.status == 200
    assert %{"cancel" => true} = Jason.decode!(heartbeat.resp_body)
  end

  test "a held workload ends cancelled when the executor says so", ctx do
    id = queued()
    {:ok, _} = Leases.claim(ctx.token_record)
    assert cancel(id).status == 202

    started = Fixtures.event(id, 1, Fixtures.started())
    stopped = Fixtures.event(id, 2, Fixtures.finished("OUTCOME_CANCELLED", "stopped"))
    assert {:ok, 2, _} = Leases.ingest(ctx.token_record, id, [started, stopped])

    assert %{state: "cancelled"} = state(id)
  end

  test "a workload that has ended answers 409 and is left as it is" do
    id = queued()
    {:ok, _} = Events.append(id, Fixtures.event(id, 1, Fixtures.started()))
    {:ok, _} = Events.append(id, Fixtures.event(id, 2, Fixtures.finished()))
    before = state(id)
    assert before.state == "completed"

    conn = cancel(id)

    assert conn.status == 409
    assert state(id) == before
  end

  test "a request with no session answers 401 and changes nothing" do
    id = queued()

    assert cancel(id, session: false).status == 401
    assert state(id).state == "queued"
  end

  test "a workload that does not exist answers 404" do
    assert cancel(Ecto.UUID.generate()).status == 404
  end

  test "the ticket's labels and comment are settled as a cancelled workload settles them", %{
    gh: gh
  } do
    id = queued()

    assert cancel(id).status == 200

    assert [{"DELETE", @issue <> "/labels/heph%3Arunning", []}, {"POST", _, [body]}] =
             StandInGitHub.writes(gh)

    assert body =~ "cancelled"
  end

  describe "moving a waiting run" do
    defp move(id, body, opts \\ []) do
      conn =
        conn(:post, "/api/workloads/#{id}/move", Jason.encode!(body))
        |> put_req_header("content-type", "application/json")

      cookies =
        conn(:get, "/")
        |> Session.start(@person, settings(), "token")
        |> then(fn c ->
          for {name, %{value: value}} <- c.resp_cookies, do: "#{name}=#{value}"
        end)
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
            |> put_req_header("x-csrf-token", Csrf.token(settings(), @person))
        end

      Router.call(conn, Router.init(settings: settings()))
    end

    test "needs the session and the token, and answers what became of it" do
      first = queued(21)
      second = queued(22)

      assert move(second, %{"to" => "top"}, session: false).status == 401
      assert move(second, %{"to" => "top"}, csrf: false).status == 403
      refute Workloads.get(second).pin_position

      assert move(second, %{"to" => "top"}).status == 200
      assert Workloads.get(second).pin_position == 1
      assert move(second, %{"sideways" => 1}).status == 400
      assert move(Ecto.UUID.generate(), %{"to" => "top"}).status == 404
      assert move("not-an-id", %{"to" => "top"}).status == 404

      ControlPlane.Repo.query!("UPDATE workloads SET state = 'running' WHERE id = $1", [
        Ecto.UUID.dump!(first)
      ])

      assert move(first, %{"to" => "top"}).status == 409
    end
  end
end
