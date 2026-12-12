defmodule ControlPlane.InteractiveSessionsTest do
  @moduledoc """
  What a person did in a run after it ended, as the worker that holds the run reports it: who,
  when it started and ended, how long. It is kept once however often it is sent, only for the
  worker that ran the run, and it holds no words: what a person typed is not a field of it, and
  nothing in what is sent can put a transcript or a token on a page. A run with a sitting counts
  as one intervention in the soak.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.Api.{Router, Settings, UsedStates}
  alias ControlPlane.{DeviceTokens, Soak, StandInWorker, Workload, Workloads}

  @person "erinversfeldcodes"
  @from ~U[2026-12-02 00:00:00Z]
  @to ~U[2026-12-03 00:00:00Z]

  setup do
    previous = Application.get_env(:control_plane, :executor_link)

    Application.put_env(:control_plane, :executor_link,
      enabled: true,
      lease_seconds: 120,
      claim_wait_ms: 60,
      reap_ms: 60_000
    )

    on_exit(fn ->
      if previous,
        do: Application.put_env(:control_plane, :executor_link, previous),
        else: Application.delete_env(:control_plane, :executor_link)
    end)

    start_supervised!(UsedStates)

    settings =
      Settings.build!(
        secret_key_base: String.duplicate("k", 64),
        client_id: "id",
        client_secret: "secret",
        base_url: "https://heph.test",
        allowed_logins: [@person],
        github: ControlPlane.StandInGitHubLogin,
        session_ttl: 3600,
        poll_ms: 10
      )

    bandit =
      start_supervised!({Bandit, plug: {Router, settings: settings}, port: 0, startup_log: false})

    {:ok, {_, port}} = ThousandIsland.listener_info(bandit)
    {:ok, %{token: mine}} = DeviceTokens.issue(@person, "laptop")
    {:ok, %{token: other}} = DeviceTokens.issue(@person, "another laptop")
    %{port: port, mine: mine, other: other}
  end

  # A run the token `mine` ran and finished, so that its lease is let go.
  defp ended_run(ctx) do
    {:ok, created} =
      workload() |> put_in(["approval", "approvedBy"], @person) |> Workloads.create()

    assert %{status: 200} = StandInWorker.claim(ctx.port, ctx.mine)

    assert %{status: 200} =
             StandInWorker.record(ctx.port, ctx.mine, created.id, %{
               "outcome" => "OUTCOME_BLOCKED",
               "question" => "which one?"
             })

    created.id
  end

  defp sitting(overrides \\ %{}) do
    Map.merge(
      %{
        "osUser" => "erin",
        "githubLogin" => "erinversfeldcodes",
        "startedAt" => "2026-12-02T10:00:00Z",
        "endedAt" => "2026-12-02T10:07:30Z",
        "seconds" => "450",
        "exitCode" => 0,
        "turnsBy" => "person",
        "process" => 4242
      },
      overrides
    )
  end

  defp report(ctx, id, sessions, token \\ nil),
    do:
      StandInWorker.request(ctx.port, :post, "/worker/workloads/#{id}/interactive-sessions",
        token: token || ctx.mine,
        body: %{interactiveSessions: sessions}
      )

  defp shown(id), do: ControlPlane.Api.Read.Workload.workload(Workloads.get(id))

  describe "a sitting is reported by the worker that ran the run, after it ended" do
    test "it is kept and read on the run with who, when and how long, as a person's", ctx do
      id = ended_run(ctx)

      assert %{status: 200, body: %{"kept" => 1}} = report(ctx, id, [sitting()])

      assert [session] = shown(id).interactive_sessions
      assert session.os_user == "erin"
      assert session.github_login == "erinversfeldcodes"
      assert session.started_at == ~U[2026-12-02 10:00:00.000000Z]
      assert session.ended_at == ~U[2026-12-02 10:07:30.000000Z]
      assert session.seconds == 450
      assert session.exit_code == 0
      assert session.turns_by == "person"
    end

    test "sending it twice keeps it once, and a sitting at another time or process is another",
         ctx do
      id = ended_run(ctx)

      assert %{status: 200} = report(ctx, id, [sitting()])
      assert %{status: 200} = report(ctx, id, [sitting(), sitting()])
      assert length(shown(id).interactive_sessions) == 1

      assert %{status: 200} = report(ctx, id, [sitting(%{"process" => 4343})])
      assert %{status: 200} = report(ctx, id, [sitting(%{"startedAt" => "2026-12-02T11:00:00Z"})])
      assert length(shown(id).interactive_sessions) == 3
    end

    test "a token that did not run it is refused, and nothing is kept", ctx do
      id = ended_run(ctx)

      assert %{status: 409} = report(ctx, id, [sitting()], ctx.other)
      assert shown(id).interactive_sessions == []

      assert %{status: 401} =
               StandInWorker.request(
                 ctx.port,
                 :post,
                 "/worker/workloads/#{id}/interactive-sessions",
                 body: %{interactiveSessions: []}
               )
    end

    test "a run that was never claimed has none to report into", ctx do
      {:ok, created} =
        workload() |> put_in(["approval", "approvedBy"], @person) |> Workloads.create()

      assert %{status: 409} = report(ctx, created.id, [sitting()])
    end

    test "a body with no list of sittings, or a time that is not one, is 400", ctx do
      id = ended_run(ctx)

      assert %{status: 400} =
               StandInWorker.request(
                 ctx.port,
                 :post,
                 "/worker/workloads/#{id}/interactive-sessions",
                 token: ctx.mine,
                 body: %{}
               )

      assert %{status: 400} = report(ctx, id, [sitting(%{"endedAt" => "yesterday"})])
      assert %{status: 400} = report(ctx, id, ["a transcript"])
      assert shown(id).interactive_sessions == []
    end
  end

  describe "nothing a person typed can be kept or shown" do
    test "a field that is not the message's, and a token or words where a name goes, are dropped",
         ctx do
      id = ended_run(ctx)

      planted =
        sitting(%{
          "transcript" => "push it with ghs_abcdefghijklmnopqrstuvwxyz0123",
          "text" => "words a person typed",
          "osUser" => "hdt_abcdefghijklmnopqrstuvwxyz0123",
          "githubLogin" => "a login that is a sentence a person typed"
        })

      assert %{status: 200} = report(ctx, id, [planted])

      assert [session] = shown(id).interactive_sessions
      assert session.os_user == nil
      assert session.github_login == nil

      assert Enum.sort(Map.keys(session)) ==
               Enum.sort(
                 ~w(ended_at exit_code github_login os_user process seconds started_at turns_by)a
               )

      seen =
        inspect(shown(id)) <>
          inspect(Repo.all(from(s in "interactive_sessions", select: map(s, [:os_user]))))

      refute seen =~ "ghs_"
      refute seen =~ "hdt_"
      refute seen =~ "typed"
    end

    test "turns are a person's whatever the report says", ctx do
      id = ended_run(ctx)

      assert %{status: 200} = report(ctx, id, [sitting(%{"turnsBy" => "agent"})])

      assert [%{turns_by: "person"}] = shown(id).interactive_sessions
    end
  end

  describe "the soak counts a run a person sat in as one intervention" do
    defp ran(ticket, hour) do
      {:ok, created} =
        workload()
        |> put_in(["ticket", "number"], Integer.to_string(ticket))
        |> Map.put("id", Ecto.UUID.generate())
        |> Workloads.create()

      started = DateTime.add(@from, hour * 3600, :second)

      Repo.update_all(from(w in Workload, where: w.id == ^created.id),
        set: [
          state: "completed",
          started_at: started,
          finished_at: DateTime.add(started, 600, :second),
          inserted_at: started
        ]
      )

      created.id
    end

    defp sat_in(id, process) do
      Repo.insert_all("interactive_sessions", [
        %{
          workload_id: Ecto.UUID.dump!(id),
          started_at: DateTime.add(@from, process, :second),
          process: process,
          os_user: "erin",
          github_login: nil,
          ended_at: DateTime.add(@from, process + 60, :second),
          seconds: 60,
          exit_code: 0,
          turns_by: "person",
          reported_at: DateTime.utc_now()
        }
      ])
    end

    test "a run with a sitting is counted, once however many it has, and one without is not" do
      sat = ran(1, 1)
      many = ran(2, 2)
      none = ran(3, 3)
      sat_in(sat, 1)
      sat_in(many, 1)
      sat_in(many, 2)
      sat_in(many, 3)

      report = Soak.report(@from, @to, 2)

      counted = for %{kind: "interactive", workload: id} <- report.interventions, do: id
      assert Enum.sort(counted) == Enum.sort([sat, many])
      refute none in counted
      refute report.passes
      assert Enum.any?(report.why, &(&1 =~ "stepped in 2 times"))
    end

    test "the other kinds of intervention are counted as they were" do
      id = ran(1, 1)
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [local_resumes: 1])
      sat_in(id, 1)

      kinds = Soak.report(@from, @to, 2).interventions |> Enum.map(& &1.kind) |> Enum.sort()

      assert kinds == ["interactive", "resumed"]
    end

    test "a run outside the window is not counted" do
      id = ran(1, -48)
      sat_in(id, 1)

      assert Soak.report(@from, @to, 2).interventions == []
    end
  end
end
