defmodule ControlPlane.Api.ContractTest do
  @moduledoc """
  What the control plane really sends to the dashboard, kept as files the dashboard's own tests parse.

  The dashboard's tests write the answers they expect from their own fixtures, so they agree with
  themselves and say nothing of what the control plane does. This test seeds a ticket and its
  runs, asks the real router for each answer the dashboard reads, and compares it with the file
  kept in `dashboard/src/contract/`. A change of what the control plane sends fails here until the
  files are written again with `UPDATE_CONTRACT=1 mix test test/control_plane/api/contract_test.exs`,
  and the dashboard's test then shows whether its parsers still read them.

  What changes from run to run (the ids the database makes and the times of the day) is put in a
  fixed form before the comparison, so that the files are the same on every machine. The names and
  the shape of every field are exactly as sent.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Test
  import Plug.Conn
  import Ecto.Query, only: [from: 2]

  alias ControlPlane.Api.{Csrf, Router, Session, Settings, UsedStates}
  alias ControlPlane.StandInSystems
  alias ControlPlane.{Events, Fixtures, StandInGitHubLogin, Workload, Workloads}

  @repository "erinversfeldcodes/gazebolang"
  @directory Path.expand("../../../../dashboard/src/contract", __DIR__)
  @secret String.duplicate("k", 64)

  # The run the answers are about, and the one it was compared with: ids that never change.
  @implementation "00000000-0000-4000-8000-000000000001"
  @review "00000000-0000-4000-8000-000000000002"
  @asked "00000000-0000-4000-8000-000000000003"
  @queued "00000000-0000-4000-8000-000000000004"
  @merged_verdict "00000000-0000-4000-8000-000000000005"
  @scheduled_verdict "00000000-0000-4000-8000-000000000006"
  @holder "00000000-0000-4000-8000-000000000007"
  @handed "00000000-0000-4000-8000-000000000008"
  @fixed_ids [
    @implementation,
    @review,
    @asked,
    @queued,
    @merged_verdict,
    @scheduled_verdict,
    @holder,
    @handed
  ]

  # Each file, the path the dashboard asks for it by, and what is checked of it besides its shape:
  # that the seeded data reached it, so that a file of empty lists does not pass for a contract.
  @answers [
    {"session", "/api/session", nil},
    {"tickets", "/api/tickets?limit=200", ["tickets", 0, "number"]},
    {"ticket", "/api/tickets/#{@repository}/12", ["paths", 0]},
    {"queue", "/api/queue", ["waiting", 0, "id"]},
    {"findings", "/api/tickets/#{@repository}/12/findings", nil},
    {"label_queue", "/api/labels/queue", ["item", "id"]},
    {"calibration", "/api/calibration", nil},
    {"schedule", "/api/schedule", nil},
    {"slo", "/api/slo", ["indicators", 0, "key"]},
    {"alerts", "/api/alerts", nil},
    {"trace", "/api/tickets/#{@repository}/12/trace", nil},
    {"attempt_diff",
     "/api/tickets/#{@repository}/12/attempts/diff?a=#{@implementation}&b=#{@review}", nil},
    {"fleet", "/api/fleet", nil},
    {"run", "/api/workloads/#{@implementation}", ["id"]},
    {"spend_days", "/api/spend/days?repository=#{@repository}&days=14", nil},
    {"spend_overview", "/api/spend/overview?days=28", ["days", 0, "totals"]},
    {"spend_merged", "/api/spend/merged?days=14", ["usd", "median"]},
    {"outcomes", "/api/outcomes?group=skill&days=28", nil},
    {"questions", "/api/questions", ["questions", 0, "question"]},
    {"account", "/api/workloads/#{@implementation}/account", ["account"]},
    {"gates", "/api/workloads/#{@implementation}/gates", ["gates", 0, "name"]},
    {"verdicts", "/api/tickets/#{@repository}/12/verdicts", ["verdicts", 0, "verdict"]},
    {"review_effort", "/api/tickets/#{@repository}/12/review-effort", nil},
    {"device_tokens", "/api/device-tokens", ["tokens", 0, "name"]},
    {"csrf", "/api/csrf", ["csrfToken"]}
  ]

  # What each write answers, and the status it answers with: a write that was made and one that was
  # refused, so that the dashboard reads the words of a refusal as well as the fact of a success.
  # A cancel of a run an executor holds is answered 202: the executor is asked to stop, and the
  # run ends when it says so.
  @writes [
    {"write_label", 200},
    {"write_label_not_on_offer", 404},
    {"write_label_bad_call", 400},
    {"write_mark", 200},
    {"write_mark_unmarked", 200},
    {"write_mark_unknown", 404},
    {"write_move", 200},
    {"write_move_bad", 400},
    {"write_cancel_queued", 200},
    {"write_cancel_held", 202},
    {"write_cancel_ended", 409},
    {"write_reply", 200},
    {"write_reply_not_waiting", 409},
    {"write_reply_unsupported", 501},
    {"write_reply_signed_in_again", 401},
    {"write_hand_over", 200},
    {"write_hand_over_not_handed", 409},
    {"write_device_token", 201},
    {"write_device_token_revoke", 200},
    {"write_device_token_revoke_unknown", 404}
  ]

  # What another test of the suite may have left behind: which tests run before this one differs from
  # one machine to the next, and these two settings are written into the record of each run made here.
  # The answers kept must not depend on them, so the module starts with them set to something else.
  setup_all do
    saved =
      for key <- [:build_commit, :build_commit_time],
          do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :build_commit, "left-behind-by-another-test")
    Application.put_env(:control_plane, :build_commit_time, "2026-12-01T10:00:00+00:00")

    on_exit(fn ->
      for {key, value} <- saved do
        case value do
          {:ok, value} -> Application.put_env(:control_plane, key, value)
          :error -> Application.delete_env(:control_plane, key)
        end
      end
    end)

    :ok
  end

  setup do
    start_supervised!(UsedStates)
    start_supervised!(ControlPlane.StandInSystems)
    StandInGitHubLogin.accept(%{"good" => "octocat"})

    saved =
      for key <- [:systems, :intake, :executor_link, :build_commit, :build_commit_time],
          do: {key, Application.fetch_env(:control_plane, key)}

    # The answers kept are of a control plane that does not know what built it.
    Application.delete_env(:control_plane, :build_commit)
    Application.delete_env(:control_plane, :build_commit_time)

    # The device tokens are served only where the control plane accepts executors.
    Application.put_env(:control_plane, :executor_link, enabled: true)

    Application.put_env(:control_plane, :systems, %{
      @repository => %{
        tracker: {ControlPlane.StandInTracker, @repository},
        code_host: {ControlPlane.StandInCodeHost, @repository}
      }
    })

    Application.put_env(:control_plane, :intake, repositories: [@repository])

    on_exit(fn ->
      Application.delete_env(:control_plane, :stand_in_logins)

      for {key, value} <- saved do
        case value do
          {:ok, value} -> Application.put_env(:control_plane, key, value)
          :error -> Application.delete_env(:control_plane, key)
        end
      end
    end)

    {:ok, %{record: token}} = ControlPlane.DeviceTokens.issue("octocat", "laptop")
    ControlPlane.DeviceTokens.seen(token)

    # The only worker of the approver of the seeded workloads is refusing claims for want of disk,
    # as it said once; it has been in touch lately, as one that refuses is.
    {:ok, %{record: desk}} = ControlPlane.DeviceTokens.issue("erinversfeldcodes", "desk")
    ControlPlane.DeviceTokens.seen(desk)
    ControlPlane.DeviceTokens.disk(desk, true, 4_100_000_000, 5_000_000_000)

    # The signed-in person's own workers: one with room, and one that refused and is refusing.
    ControlPlane.DeviceTokens.disk(token, false, 90_000_000_000, 5_000_000_000)
    {:ok, %{record: spare}} = ControlPlane.DeviceTokens.issue("octocat", "spare")
    ControlPlane.DeviceTokens.disk(spare, true, 3_000_000_000, 5_000_000_000)

    # The workers' last cleanups: one that freed space, and one that freed nothing while its
    # worker is under the floor.
    ControlPlane.DeviceTokens.cleanup(token, 3, 2_000_000_000)
    ControlPlane.DeviceTokens.cleanup(spare, 0, 0)

    seed()
    :ok
  end

  for {name, path, present} <- @answers do
    test "the answer the dashboard reads as #{name} is as it was kept" do
      body = answer(unquote(path))
      assert_reached(unquote(name), body, unquote(present))
      keep_or_compare(unquote(name), body)
    end
  end

  for {name, status} <- @writes do
    test "the answer to the write the dashboard makes as #{name} is as it was kept" do
      %{status: got, body: body} = write(unquote(name))
      assert got == unquote(status), "#{unquote(name)} answered #{got}: #{inspect(body)}"
      keep_or_compare(unquote(name), %{"status" => got, "body" => body})
    end
  end

  # A ticket waiting for a worker whose only worker refuses for want of disk is stalled, and says so
  # in the figures; the kept board and device tokens carry both, not just their shape.
  test "the board names the ticket whose only worker is refusing, and the worker says why" do
    stalled =
      for ticket <- answer("/api/tickets?limit=200")["tickets"], ticket["stalled"], do: ticket

    assert stalled != []
    assert Enum.all?(stalled, &(&1["stalled"]["waiting_for"] == "disk"))
    assert hd(stalled)["stalled"]["text"] =~ "free disk is 4.1 GB, the floor is 5 GB"

    assert %{"disk" => %{"refusing" => true, "freeBytes" => 3_000_000_000}} =
             Enum.find(answer("/api/device-tokens")["tokens"], &(&1["name"] == "spare"))

    assert %{"cleanup" => %{"removed" => 0, "freedBytes" => 0}} =
             Enum.find(answer("/api/device-tokens")["tokens"], &(&1["name"] == "spare"))

    assert %{"cleanup" => %{"removed" => 3, "freedBytes" => 2_000_000_000}} =
             Enum.find(answer("/api/device-tokens")["tokens"], &(&1["name"] == "laptop"))
  end

  # What the queue offers once a label has been written: one more labelled, one fewer remaining, and
  # the next thing a judge said, not the one that was labelled.
  test "the answer the dashboard reads as the queue after a label is as it was kept" do
    %{"item" => offered, "remaining" => before} = answer("/api/labels/queue")
    assert %{status: 200, body: %{"labelled" => true}} = write("write_label")

    body = answer("/api/labels/queue")
    assert body["labelled"] == 1
    assert body["remaining"] == before - 1
    assert body["item"]["id"] != offered["id"]
    keep_or_compare("label_queue_after_label", body)
  end

  test "every file kept is one the dashboard reads, so that none is left behind" do
    kept = @directory |> File.ls!() |> Enum.filter(&String.ends_with?(&1, ".json")) |> Enum.sort()

    expected =
      (Enum.map(@answers, fn {name, _, _} -> name <> ".json" end) ++
         Enum.map(@writes, fn {name, _} -> name <> ".json" end) ++
         ["label_queue_after_label.json"])
      |> Enum.sort()

    assert kept -- expected == [],
           "files with no answer to compare them with: #{inspect(kept -- expected)}"
  end

  # --- the world the answers are about ---

  # Two days before the start of today, at seven: far enough back to be in every window the answers
  # look back over (14 and 28 days) and never in the future, whatever day the test runs. The moments and
  # days in an answer are written as one value, so the day it is run on does not reach the kept files.
  defp base do
    DateTime.utc_now()
    |> DateTime.to_date()
    |> Date.add(-2)
    |> DateTime.new!(~T[07:00:00], "Etc/UTC")
  end

  defp make(id, number, extra, state, minutes) do
    # `changePaths` in `extra` is the ticket's list of the paths it may change.
    {paths, extra} = Map.pop(extra, "changePaths")

    {:ok, _} =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> then(&if(paths, do: put_in(&1, ["ticket", "changePaths"], paths), else: &1))
      |> Map.merge(extra)
      |> Workloads.create()

    at = DateTime.add(base(), minutes * 60, :second)

    ControlPlane.Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [state: state, inserted_at: at, updated_at: at]
    )

    id
  end

  defp events(id, kinds) do
    kinds
    |> Enum.with_index(1)
    |> Enum.each(fn {kind, sequence} ->
      # At the seed's own base, not the fixtures' fixed day: a run that started on a fixed day
      # falls out of the 14 and 28 day windows the answers look back over, and the kept files
      # then stop matching (they did on 2026-12-17, 29 days after 2026-11-18).
      time = DateTime.add(base(), sequence, :second)
      {:ok, _} = Events.append(id, Fixtures.event(id, sequence, kind, time))
    end)
  end

  defp seed do
    make(@implementation, 12, %{"changePaths" => ["docs/*.md", "README.md"]}, "completed", 0)

    events(@implementation, [
      Fixtures.started(),
      Fixtures.workspace_ready(),
      Fixtures.gate_started("format"),
      Fixtures.gate_finished("format"),
      Fixtures.agent_message("Changed the parser and pushed."),
      Fixtures.finished()
    ])

    :ok =
      Workloads.keep_record(@implementation, %{
        "outcome" => "OUTCOME_COMPLETED",
        "gates" => [%{"name" => "format", "result" => %{"outcome" => "passed"}}],
        "finishedAt" => DateTime.utc_now() |> DateTime.to_iso8601(),
        "costs" => [
          %{"unit" => "COST_UNIT_USD", "source" => "SOURCE_REPORTED_BY_RUNTIME", "amount" => 0.5}
        ],
        "pullRequest" => %{"number" => "52", "url" => "https://github.com/#{@repository}/pull/52"},
        "subagentsStarted" => 2,
        "agentSession" => %{
          "runtime" => "claude_code",
          "sessionId" => "5f0c1b9e-2d4a-4c1e-9a77-3b8e6d2f1a40",
          "container" => "heph-4242-3"
        },
        "reached" => [
          %{"kind" => "search", "target" => "tokio spawn_blocking docs"},
          %{
            "kind" => "fetch",
            "target" => "https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html"
          }
        ]
      })

    # A person sat in the run's container after it ended.
    Repo.insert_all("interactive_sessions", [
      %{
        workload_id: Ecto.UUID.dump!(@implementation),
        started_at: DateTime.utc_now(),
        process: 4242,
        os_user: "erin",
        github_login: "erinversfeldcodes",
        ended_at: DateTime.utc_now(),
        seconds: 450,
        exit_code: 0,
        turns_by: "person",
        reported_at: DateTime.utc_now()
      }
    ])

    # The pull request merged, so that what its ticket spent is in what the merged tickets cost.
    Repo.insert!(%ControlPlane.PullRequest{
      repository: @repository,
      number: 52,
      url: "https://github.com/#{@repository}/pull/52",
      state: "merged",
      checks: "passing",
      head_sha: String.duplicate("a", 40),
      base_checks: "red",
      changed_at: DateTime.utc_now(),
      refreshed_at: DateTime.utc_now()
    })

    # A ticket the agent proposed from this one, filed without the label it asked for.
    Repo.insert_all("follow_ups", [
      %{
        repository: @repository,
        ticket_number: 12,
        title_key: "the retry loop spins on an empty token",
        title: "The retry loop spins on an empty token",
        issue_number: 501,
        requested_labels: ["heph:ready"],
        proposed_at: DateTime.utc_now()
      }
    ])

    make(
      @review,
      12,
      %{"lens" => "spec", "changePaths" => ["docs/*.md", "README.md"]},
      "running",
      40
    )

    make(@asked, 20, %{}, "blocked", 10)

    :ok =
      Workloads.keep_record(@asked, %{
        "outcome" => "OUTCOME_BLOCKED",
        "question" =>
          "Which database should the guards be stored in?\nAbout: Guards survive a restart\nRecommended answer: Postgres."
      })

    # A ticket whose pull request settle handed to a person: open, and waiting for their answer.
    make(@handed, 42, %{}, "completed", 15)

    :ok =
      Workloads.keep_record(@handed, %{
        "outcome" => "OUTCOME_COMPLETED",
        "pullRequest" => %{"number" => "62", "url" => "https://github.com/#{@repository}/pull/62"}
      })

    :ok = Workloads.keep_hand_over(@handed, ["preview"], "No revision was made for it.")
    :ok = Workloads.settle(@handed)

    Repo.insert!(%ControlPlane.PullRequest{
      repository: @repository,
      number: 62,
      url: "https://github.com/#{@repository}/pull/62",
      state: "open",
      checks: "failing",
      head_sha: String.duplicate("b", 40),
      changed_at: DateTime.utc_now(),
      refreshed_at: DateTime.utc_now()
    })

    # A ticket that waits on the paths of one that is running, as the board and the queue say.
    make(@queued, 40, %{"changePaths" => ["src/a*"]}, "queued", 20)
    make(@holder, 41, %{"changePaths" => ["src/auth/**"]}, "running", 25)

    # The first verdict is written as a judge that could not read GitHub wrote one: not met, with
    # what it could not check listed and nothing under the requirement. The control plane keeps it
    # as one that could not be judged, with what was written beside it.
    for {id, trigger, verdict, status} <- [
          {@merged_verdict, "merged", "not_met", "not_met"},
          {@scheduled_verdict, "scheduled", "met", "met"}
        ] do
      id =
        make(
          id,
          12,
          %{"completeness" => %{"trigger" => %{"kind" => trigger, "pullRequest" => "9"}}},
          "completed",
          if(trigger == "merged", do: 50, else: 60)
        )

      :ok =
        Workloads.keep_record(id, %{
          "completeness" => %{
            "verdict" => verdict,
            "could_not_check" =>
              if(verdict == "not_met",
                do: ["GitHub: gh is not installed, so the pull request was not read"],
                else: []
              ),
            "requirements" =>
              [%{"text" => "Guards parse", "status" => status}] ++
                if(verdict == "met",
                  do: [%{"text" => "Existing parsers are unchanged", "status" => "met"}],
                  else: []
                )
          }
        })
    end

    :ok
  end

  # --- asking the real router ---

  defp settings do
    Settings.build!(
      secret_key_base: @secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: ["octocat"],
      github: StandInGitHubLogin,
      session_ttl: 3600,
      poll_ms: 20
    )
  end

  defp answer(path) do
    conn =
      conn(:get, path)
      |> put_req_header("cookie", "heph_session=" <> Session.token("octocat", settings(), []))
      |> Router.call(Router.init(settings: settings()))

    assert conn.status == 200, "#{path} answered #{conn.status}: #{conn.resp_body}"
    Jason.decode!(conn.resp_body)
  end

  # --- making the writes the dashboard makes ---

  # A write is made as the person signed in, with the token the control plane gave for the session
  # and the user token their login gave, as the dashboard makes it.
  defp post(path, body, opts \\ []) do
    cookies =
      conn(:get, "/")
      |> Session.start("octocat", settings(), Keyword.get(opts, :user_token, "user-token"))
      |> then(fn c -> for {name, %{value: value}} <- c.resp_cookies, do: "#{name}=#{value}" end)
      |> Enum.join("; ")

    conn =
      conn(:post, path, Jason.encode!(body))
      |> put_req_header("content-type", "application/json")
      |> put_req_header("cookie", cookies)
      |> put_req_header("x-csrf-token", Csrf.token(settings(), "octocat"))
      |> Router.call(Router.init(settings: settings()))

    %{status: conn.status, body: Jason.decode!(conn.resp_body)}
  end

  defp write("write_label") do
    %{"item" => %{"kind" => kind, "id" => id}} = answer("/api/labels/queue")
    post("/api/labels", %{kind: kind, id: id, call: "pass"})
  end

  defp write("write_label_not_on_offer"),
    do: post("/api/labels", %{kind: "finding", id: "no-such-thing", call: "pass"})

  defp write("write_label_bad_call"),
    do: post("/api/labels", %{kind: "finding", id: "no-such-thing", call: "maybe"})

  defp write("write_mark") do
    key = a_finding()
    post("/api/findings/mark", %{workload: @review, key: key, wrong: true})
  end

  defp write("write_mark_unmarked") do
    key = a_finding()
    post("/api/findings/mark", %{workload: @review, key: key, wrong: true})
    post("/api/findings/mark", %{workload: @review, key: key, wrong: false})
  end

  defp write("write_mark_unknown"),
    do: post("/api/findings/mark", %{workload: @review, key: "no-such-finding", wrong: true})

  defp write("write_move"), do: post("/api/workloads/#{@queued}/move", %{to: "top"})
  defp write("write_move_bad"), do: post("/api/workloads/#{@queued}/move", %{sideways: 1})
  defp write("write_cancel_queued"), do: post("/api/workloads/#{@queued}/cancel", %{})

  defp write("write_cancel_held") do
    token_id = Repo.one!(from(t in ControlPlane.DeviceToken, limit: 1, select: t.id))
    Fixtures.hold(@review, token_id)
    post("/api/workloads/#{@review}/cancel", %{})
  end

  defp write("write_cancel_ended"), do: post("/api/workloads/#{@implementation}/cancel", %{})

  # A tracker that can act as the person, and a code host that says they may write, so that the reply is made.
  defp write("write_reply") do
    StandInSystems.answer(:tracker, :capabilities, MapSet.new([:act_as_person]))
    StandInSystems.answer(:tracker, :comment_as, :ok)
    StandInSystems.answer(:tracker, :add_label_as, :ok)
    StandInSystems.answer(:code_host, :permission, {:ok, :write})
    post("/api/tickets/#{@repository}/20/reply", %{body: "Postgres."})
  end

  defp write("write_reply_not_waiting"),
    do: post("/api/tickets/#{@repository}/99/reply", %{body: "Postgres."})

  defp write("write_reply_unsupported"),
    do: post("/api/tickets/#{@repository}/20/reply", %{body: "Postgres."})

  defp write("write_reply_signed_in_again"),
    do: post("/api/tickets/#{@repository}/20/reply", %{body: "Postgres."}, user_token: nil)

  # Answered on the same route as a question, by a person who may write to the repository.
  defp write("write_hand_over") do
    StandInSystems.answer(:code_host, :permission, {:ok, :write})
    StandInSystems.answer(:tracker, :comment_on_ticket, :ok)
    post("/api/tickets/#{@repository}/42/reply", %{hand_over: "confirm", body: "Right."})
  end

  defp write("write_hand_over_not_handed"),
    do: post("/api/tickets/#{@repository}/99/reply", %{hand_over: "confirm", body: "Right."})

  defp write("write_device_token"), do: post("/api/device-tokens", %{name: "desktop"})

  defp write("write_device_token_revoke") do
    [%{"id" => id} | _] = answer("/api/device-tokens")["tokens"]
    post("/api/device-tokens/#{id}/revoke", %{})
  end

  defp write("write_device_token_revoke_unknown"),
    do: post("/api/device-tokens/#{Ecto.UUID.generate()}/revoke", %{})

  # A finding a lens made on the run that is being reviewed, so that there is one to mark.
  defp a_finding do
    :ok =
      Workloads.keep_record(@review, %{
        "prepushFindings" => [
          %{
            "lens" => "rust",
            "round" => 1,
            "title" => "Guards leak",
            "severity" => "P1",
            "location" => "src/a.rs:4",
            "evidence" => "it shows",
            "revision" => "change it",
            "outcome" => "OUTCOME_UNSPECIFIED",
            "saidBy" => ""
          }
        ]
      })

    %{"findings" => [%{"key" => key} | _]} = answer("/api/tickets/#{@repository}/12/findings")
    key
  end

  defp assert_reached(_name, _body, nil), do: :ok

  defp assert_reached(name, body, path) do
    found =
      Enum.reduce_while(path, body, fn
        key, acc when is_binary(key) and is_map(acc) -> {:cont, Map.get(acc, key)}
        index, acc when is_integer(index) and is_list(acc) -> {:cont, Enum.at(acc, index)}
        _, _ -> {:halt, nil}
      end)

    assert found != nil,
           "#{name} has nothing at #{inspect(path)}: the seeded data did not reach the answer"
  end

  # --- keeping, and comparing ---

  defp keep_or_compare(name, body) do
    file = Path.join(@directory, name <> ".json")
    Process.put(:contract_spans, %{})
    text = body |> stabilise() |> clock_free(name) |> pretty() |> Kernel.<>("\n")

    if System.get_env("UPDATE_CONTRACT") == "1" do
      File.mkdir_p!(@directory)
      File.write!(file, text)
    else
      assert File.exists?(file),
             "#{name}.json is not kept: run with UPDATE_CONTRACT=1 to write it, and commit it"

      kept = File.read!(file)

      assert kept == text,
             "what the control plane sends as #{name} has changed from dashboard/src/contract/#{name}.json: " <>
               "run with UPDATE_CONTRACT=1 to write it again, then run the dashboard's tests." <>
               differences(kept, text)
    end
  end

  # The first lines that differ, kept and sent, so that a failure on a machine nobody can reach says what changed.
  defp differences(kept, sent) do
    kept = String.split(kept, "\n")
    sent = String.split(sent, "\n")

    lines =
      kept
      |> Enum.zip(sent)
      |> Enum.with_index(1)
      |> Enum.reject(fn {{a, b}, _} -> a == b end)
      |> Enum.take(12)
      |> Enum.map(fn {{a, b}, n} ->
        "\n  line #{n}: kept #{String.trim(a)} | sent #{String.trim(b)}"
      end)

    sizes =
      if length(kept) == length(sent),
        do: "",
        else: "\n  the kept file has #{length(kept)} lines, the answer #{length(sent)}"

    sizes <> Enum.join(lines)
  end

  @uuid ~r/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/
  @span ~r/\A[0-9a-f]{16}\z/
  @moment ~r/\A\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?\z/
  @day ~r/\A\d{4}-\d\d-\d\d\z/

  # What differs from one run to the next is put in one form: an id the database made, a time of day,
  # and a signed token. Everything else, the names, the order and the numbers, stays as it was sent.
  defp stabilise(value) when is_map(value),
    do: Map.new(value, fn {k, v} -> {k, stabilise_field(k, v)} end)

  defp stabilise(value) when is_list(value), do: Enum.map(value, &stabilise/1)

  defp stabilise(value) when is_binary(value) do
    cond do
      Regex.match?(@span, value) -> stable_span(value)
      Regex.match?(@uuid, value) -> Regex.replace(@uuid, value, &stable_uuid/1)
      Regex.match?(@moment, value) -> "2026-01-01T00:00:00Z"
      Regex.match?(@day, value) -> "2026-01-01"
      true -> value
    end
  end

  defp stabilise(value), do: value

  # The hours a ticket took to merge are counted from the day its pull request merged, which here
  # is the day the test runs, so the means and medians of the outcomes change with the clock.
  defp clock_free(body, "outcomes"), do: clock_free(body)

  # How many hours ago a ticket was approved is what the time of day makes it.
  defp clock_free(body, "slo"), do: hours_free(body)
  defp clock_free(body, _name), do: body

  defp hours_free(%{} = map), do: Map.new(map, fn {k, v} -> {k, hours_free(v)} end)
  defp hours_free(list) when is_list(list), do: Enum.map(list, &hours_free/1)

  defp hours_free(text) when is_binary(text),
    do: Regex.replace(~r/\d+\.\d+ hours/, text, "0.0 hours")

  defp hours_free(value), do: value

  defp clock_free(%{} = map),
    do:
      Map.new(map, fn
        {k, v} when k in ["mean", "median"] and is_float(v) -> {k, 0.0}
        {k, v} -> {k, clock_free(v)}
      end)

  defp clock_free(list) when is_list(list), do: Enum.map(list, &clock_free/1)
  defp clock_free(value), do: value

  defp stabilise_field("csrfToken", _), do: "a-signed-token"
  defp stabilise_field("token", value) when is_binary(value), do: "a-device-token-given-once"
  defp stabilise_field(_key, value), do: stabilise(value)

  # The ids the test fixed are kept; the ones the database made are all the same one.
  defp stable_uuid(value) do
    if value in @fixed_ids, do: value, else: "00000000-0000-4000-8000-0000000000ff"
  end

  # A span's id is made from the ids of the run it is of, so it changes with them. It is named by when it was
  # first met, which keeps what a span refers to another by, and nothing else of it.
  defp stable_span(value) do
    known = Process.get(:contract_spans, %{})

    case known do
      %{^value => name} ->
        name

      _ ->
        name = "span-" <> String.pad_leading(Integer.to_string(map_size(known) + 1), 3, "0")
        Process.put(:contract_spans, Map.put(known, value, name))
        name
    end
  end

  # JSON with its keys in order, so that a file is the same whatever order the control plane built the map in.
  defp pretty(value), do: pretty(value, 0)

  defp pretty(map, depth) when is_map(map) and map_size(map) == 0 and depth >= 0, do: "{}"

  defp pretty(map, depth) when is_map(map) do
    inner = String.duplicate("  ", depth + 1)

    fields =
      map
      |> Enum.sort_by(&elem(&1, 0))
      |> Enum.map_join(",\n", fn {k, v} ->
        inner <> Jason.encode!(k) <> ": " <> pretty(v, depth + 1)
      end)

    "{\n" <> fields <> "\n" <> String.duplicate("  ", depth) <> "}"
  end

  defp pretty([], _), do: "[]"

  defp pretty(list, depth) when is_list(list) do
    inner = String.duplicate("  ", depth + 1)
    items = Enum.map_join(list, ",\n", fn v -> inner <> pretty(v, depth + 1) end)
    "[\n" <> items <> "\n" <> String.duplicate("  ", depth) <> "]"
  end

  defp pretty(scalar, _), do: Jason.encode!(scalar)
end
