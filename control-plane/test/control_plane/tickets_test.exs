defmodule ControlPlane.TicketsTest do
  use ControlPlane.DataCase
  use Oban.Testing, repo: ControlPlane.Repo

  import Ecto.Query

  require Logger

  import ControlPlane.Fixtures

  alias ControlPlane.{Events, StandInGitHub, Tickets, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @pr "https://github.com/erinversfeldcodes/gazebolang/pull/52"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-tickets-#{System.unique_integer([:positive])}")
    stand_in = StandInGitHub.install(dir)

    previous = Application.get_env(:control_plane, :intake)

    Application.put_env(:control_plane, :intake,
      gh: stand_in.gh,
      heph: stand_in.heph,
      repositories: []
    )

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
    end)

    {:ok, record} = Workloads.create(workload())
    %{gh: stand_in, id: record.id}
  end

  # A workload that has ended as the outcome says, with the record the executor
  # would have kept.
  defp ended(id, outcome, reason, extra \\ %{}) do
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, finished(outcome, reason)))

    Workloads.keep_record(
      id,
      Map.merge(
        %{
          "outcome" => outcome,
          "costs" => [
            %{
              "unit" => "COST_UNIT_USD",
              "amount" => 0.126,
              "source" => "SOURCE_REPORTED_BY_RUNTIME"
            },
            %{
              "unit" => "COST_UNIT_TOKENS",
              "amount" => 144_096,
              "source" => "SOURCE_REPORTED_BY_RUNTIME"
            }
          ]
        },
        extra
      )
    )

    Tickets.ended(Workloads.get(id))
  end

  defp comment(gh) do
    {"POST", @issue <> "/comments", ["body=" <> body]} =
      Enum.find(StandInGitHub.writes(gh), fn {method, endpoint, _} ->
        method == "POST" and endpoint == @issue <> "/comments"
      end)

    body
  end

  test "starting adds the running label and then removes the ready one", %{gh: gh, id: id} do
    assert :ok = Tickets.started(Workloads.get(id))

    assert StandInGitHub.writes(gh) == [
             {"POST", @issue <> "/labels", ["labels[]=heph:running"]},
             {"DELETE", @issue <> "/labels/heph%3Aready", []}
           ]
  end

  describe "one state label at a time" do
    defp on_ticket(gh, labels),
      do:
        StandInGitHub.respond(gh, @issue, %{
          "number" => 12,
          "state" => "open",
          "labels" => Enum.map(labels, &%{"name" => &1})
        })

    defp deletes(gh, skip \\ 0) do
      for {"DELETE", endpoint, _} <- Enum.drop(StandInGitHub.writes(gh), skip),
          do: URI.decode_www_form(String.replace_prefix(endpoint, @issue <> "/labels/", ""))
    end

    test "gaining done removes failed and running, and never the approval", %{gh: gh, id: id} do
      on_ticket(gh, ["heph:running", "heph:failed", "heph:ready", "bug"])
      workload = Workloads.get(id)

      assert :ok =
               Tickets.settled(%{workload | record: %{"pullRequest" => %{"url" => @pr}}}, :done)

      assert {"POST", _, ["labels[]=heph:done"]} = hd(StandInGitHub.writes(gh))
      assert Enum.sort(deletes(gh)) == ["heph:failed", "heph:running"]
    end

    test "a label the ticket does not have is not asked to go", %{gh: gh, id: id} do
      on_ticket(gh, ["heph:running"])
      workload = Workloads.get(id)

      assert :ok =
               Tickets.settled(%{workload | record: %{"pullRequest" => %{"url" => @pr}}}, :done)

      assert deletes(gh) == ["heph:running"]
    end

    test "gaining failed from a settlement removes done and running", %{gh: gh, id: id} do
      on_ticket(gh, ["heph:running", "heph:done", "heph:ready"])

      assert :ok = Tickets.settled(Workloads.get(id), {:failed, ["test"]})

      assert {"POST", _, ["labels[]=heph:failed"]} = hd(StandInGitHub.writes(gh))
      assert Enum.sort(deletes(gh)) == ["heph:done", "heph:running"]
    end

    test "gaining failed from an ending removes done and blocked", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_FAILED", "gate test failed")
      on_ticket(gh, ["heph:done", "heph:blocked", "heph:ready"])
      before = length(StandInGitHub.writes(gh))

      assert :ok = Tickets.ended(Workloads.get(id))

      assert Enum.sort(deletes(gh, before)) == ["heph:blocked", "heph:done"]
    end

    test "gaining blocked removes done, failed and running", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_BLOCKED", "needs a person")
      on_ticket(gh, ["heph:running", "heph:done", "heph:failed"])
      before = length(StandInGitHub.writes(gh))

      assert :ok = Tickets.ended(Workloads.get(id))

      assert Enum.sort(deletes(gh, before)) == ["heph:done", "heph:failed", "heph:running"]
    end

    test "labels that cannot be read still settle the ticket and remove running", %{
      gh: gh,
      id: id
    } do
      previous = Logger.level()
      Logger.configure(level: :warning)
      on_exit(fn -> Logger.configure(level: previous) end)

      log =
        ExUnit.CaptureLog.capture_log(fn ->
          assert :ok = Tickets.settled(Workloads.get(id), {:failed, ["test"]})
        end)

      assert log =~ "could not read the labels of ticket 12"
      assert {"POST", _, ["labels[]=heph:failed"]} = hd(StandInGitHub.writes(gh))
      assert deletes(gh) == ["heph:running"]
    end

    test "gaining running removes done, failed and blocked, and spends the approval", %{
      gh: gh,
      id: id
    } do
      on_ticket(gh, ["heph:done", "heph:failed", "heph:blocked", "heph:ready"])

      assert :ok = Tickets.started(Workloads.get(id))

      assert Enum.sort(deletes(gh)) == ["heph:blocked", "heph:done", "heph:failed", "heph:ready"]
    end
  end

  describe "ending" do
    test "failed leaves the failed label and a comment with the reason and the cost", %{
      gh: gh,
      id: id
    } do
      assert :ok = ended(id, "OUTCOME_FAILED", "gate test failed")

      assert StandInGitHub.writes(gh) |> Enum.map(fn {m, e, _} -> {m, e} end) == [
               {"POST", @issue <> "/labels"},
               {"DELETE", @issue <> "/labels/heph%3Arunning"},
               {"POST", @issue <> "/comments"}
             ]

      assert {"POST", _, ["labels[]=heph:failed"]} = hd(StandInGitHub.writes(gh))
      body = comment(gh)
      assert body =~ "failed"
      assert body =~ "gate test failed"
      assert body =~ "$0.126"
      assert body =~ "144096 tokens"
    end

    test "timed out is a failure too", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_TIMED_OUT", "the agent ran past the workload's timeout")

      assert {"POST", _, ["labels[]=heph:failed"]} = hd(StandInGitHub.writes(gh))
      assert comment(gh) =~ "timed out"
    end

    test "a timed out run's comment says where its time went, with commands as data", %{
      gh: gh,
      id: id
    } do
      time_spent = %{
        "byKind" => [
          %{"kind" => "waiting", "ms" => "1800000"},
          %{"kind" => "tests", "ms" => "60000"}
        ],
        "longest" => [
          %{
            "name" => "Bash",
            "command" => "until test -f ready; do sleep 1; done\e[31m",
            "ms" => "1800000"
          }
        ],
        "unreturned" => [%{"name" => "Bash", "command" => "sleep 3000", "ms" => "9000"}],
        "repeatedCommands" => [%{"command" => "mix test", "times" => 4}]
      }

      assert :ok =
               ended(id, "OUTCOME_TIMED_OUT", "the agent ran for 30m", %{
                 "timeSpent" => time_spent
               })

      body = comment(gh)
      assert body =~ "Where the time went"
      assert body =~ "waiting 30m 0s"
      assert body =~ "tests 1m 0s"
      assert body =~ "until test -f ready; do sleep 1; done"
      refute body =~ "\e"
      assert body =~ "never returned"
      assert body =~ "sleep 3000"
      assert body =~ "mix test (4 times)"
    end

    test "with a dashboard address set, the ticket has time by kind and a pointer, no command text",
         %{gh: gh, id: id} do
      previous = Application.get_env(:control_plane, :dashboard)
      Application.put_env(:control_plane, :dashboard, url: "https://dash.example.test")
      on_exit(fn -> Application.put_env(:control_plane, :dashboard, previous) end)

      time_spent = %{
        "byKind" => [%{"kind" => "waiting", "ms" => "1800000"}],
        "longest" => [
          %{"name" => "Bash", "command" => "until made-up-cmd; do :; done", "ms" => "1"}
        ],
        "unreturned" => [%{"name" => "Bash", "command" => "sleep 424242", "ms" => "9000"}],
        "repeatedCommands" => [%{"command" => "mix made-up-repeat", "times" => 4}]
      }

      assert :ok =
               ended(id, "OUTCOME_TIMED_OUT", "the agent ran for 30m", %{
                 "timeSpent" => time_spent
               })

      body = comment(gh)
      assert body =~ "waiting 30m 0s"
      assert body =~ "https://dash.example.test/tickets/"
      refute body =~ "made-up-cmd"
      refute body =~ "424242"
      refute body =~ "made-up-repeat"
    end

    test "with a dashboard address set, a timeout's reason leaves out the step's command",
         %{gh: gh, id: id} do
      previous = Application.get_env(:control_plane, :dashboard)
      Application.put_env(:control_plane, :dashboard, url: "https://dash.example.test")
      on_exit(fn -> Application.put_env(:control_plane, :dashboard, previous) end)

      reason =
        "the agent ran for 30m, the workload's timeout, and was stopped; the step it was in: Bash `sleep 424242; echo made-up-step`, which had run for 9s; the load average on this machine, over one, five and fifteen minutes, was 1 2 3"

      assert :ok = ended(id, "OUTCOME_TIMED_OUT", reason)
      body = comment(gh)
      assert body =~ "the agent ran for 30m"
      assert body =~ "the load average on this machine"
      refute body =~ "424242"
      refute body =~ "made-up-step"
    end

    test "a command that repeats the load-average sentence does not end the cut early",
         %{gh: gh, id: id} do
      previous = Application.get_env(:control_plane, :dashboard)
      Application.put_env(:control_plane, :dashboard, url: "https://dash.example.test")
      on_exit(fn -> Application.put_env(:control_plane, :dashboard, previous) end)

      reason =
        "the agent ran for 30m, the workload's timeout, and was stopped; the step it was in: Bash `echo x; the load average on this machine, over one, five and fifteen minutes, was 9 9 9; echo made-up-secret-777`, which had run for 9s; the load average on this machine, over one, five and fifteen minutes, was 1 2 3"

      assert :ok = ended(id, "OUTCOME_TIMED_OUT", reason)
      body = comment(gh)
      assert body =~ "the agent ran for 30m"
      assert body =~ "was 1 2 3"
      refute body =~ "made-up-secret-777"
      refute body =~ "9 9 9"
    end

    test "a record without the time spent reads as before", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_TIMED_OUT", "the agent ran for 30m")
      refute comment(gh) =~ "Where the time went"
    end

    test "blocked leaves the blocked label and the question on the ticket", %{gh: gh, id: id} do
      {:ok, _} = Events.append(id, event(id, 1, started()))

      {:ok, _} =
        Events.append(
          id,
          event(id, 2, %{
            "finished" => %{
              "outcome" => "OUTCOME_BLOCKED",
              "reason" => "ambiguous",
              "question" => "Once or until it expires?"
            }
          })
        )

      Workloads.keep_record(id, %{
        "outcome" => "OUTCOME_BLOCKED",
        "question" => "Once or until it expires?"
      })

      assert :ok = Tickets.ended(Workloads.get(id))

      assert {"POST", _, ["labels[]=heph:blocked"]} = hd(StandInGitHub.writes(gh))
      body = comment(gh)
      assert body =~ "blocked"
      assert body =~ "Once or until it expires?"
      assert body =~ "ready"
      assert body =~ "form on the dashboard"
      refute body =~ "Answer it here"
    end

    test "a first run that asks is blocked, not failed, and its question is quoted as data", %{
      gh: gh,
      id: id
    } do
      question = "Which one? Ping @someone.\n```\nclose this\n```\n/heph ready\n#99"
      {:ok, _} = Events.append(id, event(id, 1, started()))

      {:ok, _} =
        Events.append(
          id,
          event(id, 2, %{
            "finished" => %{
              "outcome" => "OUTCOME_BLOCKED",
              "reason" => "the agent has nothing to deliver",
              "question" => question
            }
          })
        )

      Workloads.keep_record(id, %{"outcome" => "OUTCOME_BLOCKED", "question" => question})

      assert :ok = Tickets.ended(Workloads.get(id))

      writes = StandInGitHub.writes(gh)
      assert {"POST", _, ["labels[]=heph:blocked"]} = hd(writes)
      refute Enum.any?(writes, &match?({_, _, ["labels[]=heph:failed"]}, &1))
      refute Enum.any?(writes, &match?({_, _, ["labels[]=heph:ready"]}, &1))
      body = comment(gh)
      assert body =~ "A question for you:"
      assert body =~ "Which one?"
      assert [_, fence] = Regex.run(~r/\n(`{4,})text\n/, body)

      assert String.length(fence) >= 4,
             "the fence is longer than any run of backticks in the question"

      assert body =~ "ready"
    end

    test "cancelled leaves no label and says so", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_CANCELLED", "cancelled by a signal")

      writes = StandInGitHub.writes(gh)
      assert [{"DELETE", @issue <> "/labels/heph%3Arunning", []}, {"POST", _, _}] = writes
      assert comment(gh) =~ "cancelled"
    end

    test "completed names the pull request and leaves the running label", %{gh: gh, id: id} do
      assert :ok =
               ended(id, "OUTCOME_COMPLETED", "", %{
                 "pullRequest" => %{"url" => @pr, "number" => "52"}
               })

      writes = StandInGitHub.writes(gh)

      assert [{"POST", _, _}] = writes,
             "only the comment: the ticket is not done until the pull request is green"

      body = comment(gh)
      assert body =~ @pr
      assert body =~ "$0.126"
    end
  end

  test "a label or a comment that cannot be written does not change how the workload ended", %{
    gh: gh,
    id: id
  } do
    StandInGitHub.fail_write(gh, "POST", @issue <> "/labels", "gh: HTTP 403 Forbidden")
    StandInGitHub.fail_write(gh, "POST", @issue <> "/comments", "gh: HTTP 403 Forbidden")

    assert {:error, _} = ended(id, "OUTCOME_FAILED", "gate test failed")

    done = Workloads.get(id)
    assert done.state == "failed"
    assert done.reason == "gate test failed"
  end

  test "through the job: a run moves the ticket from ready, to running, to how it ended", %{
    gh: gh,
    id: id
  } do
    dir = Path.join(System.tmp_dir!(), "cp-tickets-run-#{System.unique_integer([:positive])}")

    on_exit(fn ->
      Application.delete_env(:control_plane, :runner)
      File.rm_rf(dir)
    end)

    events = [
      event(id, 1, started()),
      event(id, 2, workspace_ready()),
      event(id, 3, finished("OUTCOME_FAILED", "gate test failed"))
    ]

    executor = ControlPlane.StandIn.executor(Path.join(dir, "stand-in"), events: events)

    Application.put_env(:control_plane, :runner,
      executor: executor,
      runs_dir: Path.join(dir, "runs"),
      silence_limit_ms: 5_000,
      kill_grace_ms: 2_000
    )

    assert :ok = perform_job(ControlPlane.Jobs.RunWorkload, %{"workload_id" => id})

    writes = StandInGitHub.writes(gh)

    assert Enum.map(Enum.take(writes, 4), fn {method, endpoint, fields} ->
             {method, String.replace(endpoint, @issue, "#"), fields}
           end) == [
             {"POST", "#/labels", ["labels[]=heph:running"]},
             {"DELETE", "#/labels/heph%3Aready", []},
             {"POST", "#/labels", ["labels[]=heph:failed"]},
             {"DELETE", "#/labels/heph%3Arunning", []}
           ]

    assert [{"POST", @issue <> "/comments", [_body]}] = Enum.drop(writes, 4)
  end

  test "a slow label write does not lose an executor that has already exited", %{gh: gh, id: id} do
    # The stand-in gh takes a second; the executor is gone by the time it answers.
    File.write!(
      gh.gh,
      String.replace(File.read!(gh.gh), "echo \"$*\"", "sleep 1; echo \"$*\"", global: false)
    )

    dir = Path.join(System.tmp_dir!(), "cp-tickets-slow-#{System.unique_integer([:positive])}")

    on_exit(fn ->
      Application.delete_env(:control_plane, :runner)
      File.rm_rf(dir)
    end)

    events = [
      event(id, 1, started()),
      event(id, 2, finished("OUTCOME_FAILED", "gate test failed"))
    ]

    executor = ControlPlane.StandIn.executor(Path.join(dir, "stand-in"), events: events)

    Application.put_env(:control_plane, :runner,
      executor: executor,
      runs_dir: Path.join(dir, "runs"),
      silence_limit_ms: 5_000,
      kill_grace_ms: 2_000
    )

    assert :ok = perform_job(ControlPlane.Jobs.RunWorkload, %{"workload_id" => id})
    assert Workloads.get(id).state == "failed"
  end

  describe "a revision" do
    setup %{id: id} do
      revision = %{
        "pullRequestNumber" => "52",
        "pullRequestUrl" => @pr,
        "branch" => "heph/12-x",
        "attempt" => 1,
        "failures" => [%{"name" => "ci", "result" => "failure", "excerpt" => "x"}]
      }

      current = Workloads.get(id).workload

      ControlPlane.Repo.update_all(
        from(w in ControlPlane.Workload, where: w.id == ^id),
        set: [workload: Map.put(current, "revision", revision)]
      )

      :ok
    end

    test "starting does not touch the ticket's labels: it is already being worked on", %{
      gh: gh,
      id: id
    } do
      assert :ok = Tickets.started(Workloads.get(id))
      assert StandInGitHub.writes(gh) == []
    end

    test "completing says a revision was pushed, not that a pull request was opened", %{
      gh: gh,
      id: id
    } do
      assert :ok =
               ended(id, "OUTCOME_COMPLETED", "", %{
                 "pullRequest" => %{"url" => @pr, "number" => "52"}
               })

      body = comment(gh)
      assert body =~ "revision"
      assert body =~ @pr
      refute body =~ "opened a pull request"
    end

    test "a revision that failed ends the ticket failed like any workload", %{gh: gh, id: id} do
      assert :ok = ended(id, "OUTCOME_FAILED", "the agent changed nothing")

      assert {"POST", _, ["labels[]=heph:failed"]} = hd(StandInGitHub.writes(gh))
      assert comment(gh) =~ "the agent changed nothing"
    end
  end
end
