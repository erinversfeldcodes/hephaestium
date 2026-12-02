defmodule ControlPlane.AgentTextPointerTest do
  @moduledoc """
  Both repositories are public, so what an agent wrote is read behind the login. When the
  dashboard's address is configured, the comment on the ticket (and on the pull request) says
  the outcome, what was spent and where to read the run, and carries none of the agent's words.
  When it is not configured the comment is what it always was: nothing is taken off the ticket
  for a link that does not exist.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Events, StandInGitHub, Tickets, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @pr "https://github.com/#{@repo}/pull/52"
  @dashboard "https://heph.example.test"

  @account "I read lib/secret_plan.ex and the payroll gap is the cause."
  @question "Should I touch /srv/private/keys.pem?"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-pointer-#{System.unique_integer([:positive])}")
    stand_in = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)

    Application.put_env(:control_plane, :intake,
      gh: stand_in.gh,
      heph: stand_in.heph,
      repositories: []
    )

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.delete_env(:control_plane, :dashboard)
      File.rm_rf(dir)
    end)

    {:ok, record} = Workloads.create(workload())
    %{gh: stand_in, id: record.id}
  end

  defp configure, do: Application.put_env(:control_plane, :dashboard, url: @dashboard)

  defp as_revision(id) do
    current = Workloads.get(id).workload

    ControlPlane.Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^id),
      set: [
        workload:
          Map.put(current, "revision", %{
            "pullRequestNumber" => "52",
            "pullRequestUrl" => @pr,
            "branch" => "heph/12-x",
            "attempt" => 1,
            "failures" => [%{"name" => "ci", "result" => "failure", "excerpt" => "x"}]
          })
      ]
    )
  end

  defp end_run(id, outcome, record \\ %{}) do
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, agent_message(@account)))
    {:ok, _} = Events.append(id, event(id, 3, finished(outcome, "stopped")))

    Workloads.keep_record(
      id,
      Map.merge(
        %{
          "outcome" => outcome,
          "costs" => [%{"unit" => "COST_UNIT_USD", "amount" => 0.5}]
        },
        record
      )
    )

    Tickets.ended(Workloads.get(id))
  end

  defp comments(gh, endpoint) do
    for {"POST", ^endpoint, ["body=" <> body]} <- StandInGitHub.writes(gh), do: body
  end

  defp ticket_comment(gh), do: gh |> comments(@issue <> "/comments") |> hd()

  defp link(id), do: "#{@dashboard}/tickets/#{@repo}/12#run-#{id}"

  describe "with the dashboard's address configured" do
    setup do
      configure()
    end

    test "a failed first run says outcome, cost and link, and none of the agent's words",
         %{gh: gh, id: id} do
      assert :ok = end_run(id, "OUTCOME_FAILED")

      body = ticket_comment(gh)
      assert body =~ "the workload failed"
      assert body =~ "$0.50"
      assert body =~ link(id)
      refute body =~ "secret_plan"
      refute body =~ "payroll"
      refute body =~ "The agent's account of what it found"
    end

    test "a run's reason is a fixed class and none of the agent's or the machine's words", %{
      gh: gh,
      id: id
    } do
      {:ok, _} = Events.append(id, event(id, 1, started()))

      {:ok, _} =
        Events.append(
          id,
          event(
            id,
            2,
            finished("OUTCOME_FAILED", "gate test failed: /Users/payroll/secret.rs:12")
          )
        )

      Workloads.keep_record(id, %{"outcome" => "OUTCOME_FAILED"})

      assert :ok = Tickets.ended(Workloads.get(id))

      body = ticket_comment(gh)
      assert body =~ "Why: a gate failed"
      refute body =~ "payroll"
      refute body =~ "secret.rs"
    end

    test "a reason that is none of the known kinds is only that the run ended as it did", %{
      gh: gh,
      id: id
    } do
      {:ok, _} = Events.append(id, event(id, 1, started()))

      {:ok, _} =
        Events.append(
          id,
          event(
            id,
            2,
            finished("OUTCOME_FAILED", "the agent printed SECRET_SENTINEL and gave up")
          )
        )

      Workloads.keep_record(id, %{"outcome" => "OUTCOME_FAILED"})

      assert :ok = Tickets.ended(Workloads.get(id))

      body = ticket_comment(gh)
      assert body =~ "Why: the run failed"
      refute body =~ "SECRET_SENTINEL"
    end

    test "a verdict's evidence and a review's findings never reach the ticket comment", %{
      gh: gh,
      id: id
    } do
      assert :ok =
               end_run(id, "OUTCOME_FAILED", %{
                 "completeness" => %{
                   "verdict" => "not_met",
                   "requirements" => [%{"evidence" => %{"detail" => "payroll_sentinel"}}]
                 },
                 "review" => %{
                   "findings" => [%{"title" => "finding_sentinel", "evidence" => "keys.pem"}]
                 }
               })

      body = ticket_comment(gh)
      assert body =~ link(id)
      refute body =~ "payroll_sentinel"
      refute body =~ "finding_sentinel"
      refute body =~ "keys.pem"
    end

    test "a blocked first run points to its question and carries none of it", %{gh: gh, id: id} do
      assert :ok = end_run(id, "OUTCOME_BLOCKED", %{"question" => @question})

      body = ticket_comment(gh)
      assert body =~ "the workload is blocked"
      assert body =~ link(id)
      assert body =~ "ready"
      refute body =~ "keys.pem"
      refute body =~ "A question for you:\n\n```"
      refute body =~ "secret_plan"
    end

    test "a revision says outcome and link on the ticket and on its pull request", %{
      gh: gh,
      id: id
    } do
      as_revision(id)

      assert :ok =
               end_run(id, "OUTCOME_FAILED", %{"pullRequest" => %{"url" => @pr, "number" => "52"}})

      ticket = ticket_comment(gh)
      assert ticket =~ "the revision failed"
      assert ticket =~ link(id)
      refute ticket =~ "secret_plan"

      assert [pull_request] = comments(gh, "repos/#{@repo}/issues/52/comments")
      assert pull_request =~ "revision 1"
      assert pull_request =~ link(id)
      refute pull_request =~ "secret_plan"
    end
  end

  describe "the other places a reason is posted, with the dashboard's address configured" do
    setup do
      configure()
    end

    defp evaluation_that(id, outcome, reason) do
      current = Workloads.get(id).workload

      ControlPlane.Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^id),
        set: [workload: Map.put(current, "completeness", %{"skillDocument" => "x"})]
      )

      {:ok, _} = Events.append(id, event(id, 1, started()))
      {:ok, _} = Events.append(id, event(id, 2, finished(outcome, reason)))
      Workloads.keep_record(id, %{"outcome" => outcome})
      Tickets.ended(Workloads.get(id))
    end

    test "a judgement that failed says only which kind, and not what the executor said", %{
      gh: gh,
      id: id
    } do
      assert :ok = evaluation_that(id, "OUTCOME_FAILED", "REASON_SENTINEL at /Users/payroll")

      body = ticket_comment(gh)
      assert body =~ "could not be completed"
      refute body =~ "REASON_SENTINEL"
      refute body =~ "payroll"
    end

    test "the findings that held a pull request back are counted and pointed to, not quoted" do
      text =
        ControlPlane.Settle.found(
          [
            %{
              lens: "rust",
              finding: %{
                "severity" => "P1",
                "title" => "TITLE_SENTINEL",
                "evidence" => "keys.pem is read",
                "revision" => "REVISION_SENTINEL"
              }
            }
          ],
          {@repo, 12}
        )

      assert text =~ "1 blocking finding"
      assert text =~ "#{@dashboard}/tickets/#{@repo}/12"
      refute text =~ "TITLE_SENTINEL"
      refute text =~ "keys.pem"
    end

    test "each revision's reason, when the revisions ran out, is only a kind" do
      assert ControlPlane.Settle.revision_line("failed", "REASON_SENTINEL in /Users/x", 1) =~
               "revision 1: failed"

      refute ControlPlane.Settle.revision_line("failed", "REASON_SENTINEL in /Users/x", 1) =~
               "SENTINEL"
    end
  end

  describe "a review, with the dashboard's address configured" do
    setup do
      configure()
    end

    defp reviewed(id, findings, notes) do
      review =
        Workloads.get(id).workload
        |> Map.put("id", Ecto.UUID.generate())
        |> Map.put("review", %{
          "pullRequestNumber" => "52",
          "pullRequestUrl" => @pr,
          "lens" => "rust",
          "lensDocument" => "the rust lens"
        })

      {:ok, record} = Workloads.create(review, parent: id)
      {:ok, _} = Events.append(record.id, event(record.id, 1, started()))
      {:ok, _} = Events.append(record.id, event(record.id, 2, finished("OUTCOME_COMPLETED", "")))

      Workloads.keep_record(record.id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "review" => %{
          "verdict" => "needs_revision",
          "commit" => "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5",
          "findings" => findings,
          "notes" => notes
        }
      })

      Workloads.get(record.id)
    end

    test "says how many findings and where to read them, and none of their words", %{
      gh: gh,
      id: id
    } do
      workload =
        reviewed(
          id,
          [
            %{
              "severity" => "P1",
              "blocking" => true,
              "title" => "TITLE_SENTINEL",
              "evidence" => "keys.pem is read",
              "revision" => "REVISION_SENTINEL",
              "location" => %{"path" => "secret/path.rs", "line" => 3.0}
            }
          ],
          ["NOTE_SENTINEL"]
        )

      assert :ok = Tickets.ended(workload)

      [body] = comments(gh, "repos/#{@repo}/issues/52/comments")
      assert body =~ "needs_revision"
      assert body =~ "1 finding, 1 of them blocking"
      assert body =~ link(workload.id)

      for sentinel <- [
            "TITLE_SENTINEL",
            "REVISION_SENTINEL",
            "NOTE_SENTINEL",
            "keys.pem",
            "secret/path"
          ] do
        refute body =~ sentinel, sentinel
      end
    end

    test "a review that could not be made says only that, and not why in the agent's words", %{
      gh: gh,
      id: id
    } do
      {:ok, review} =
        Workloads.get(id).workload
        |> Map.put("id", Ecto.UUID.generate())
        |> Map.put("review", %{
          "pullRequestNumber" => "52",
          "lens" => "rust",
          "lensDocument" => "x"
        })
        |> Workloads.create(parent: id)

      {:ok, _} = Events.append(review.id, event(review.id, 1, started()))

      {:ok, _} =
        Events.append(
          review.id,
          event(review.id, 2, finished("OUTCOME_FAILED", "REASON_SENTINEL in /Users/payroll"))
        )

      Workloads.keep_record(review.id, %{"outcome" => "OUTCOME_FAILED"})

      assert :ok = Tickets.ended(Workloads.get(review.id))

      [body] = comments(gh, "repos/#{@repo}/issues/52/comments")
      assert body =~ "could not review"
      refute body =~ "REASON_SENTINEL"
      refute body =~ "payroll"
    end
  end

  describe "without the dashboard's address" do
    test "the findings that held a pull request back are quoted, as they were" do
      text =
        ControlPlane.Settle.found(
          [
            %{
              lens: "rust",
              finding: %{"severity" => "P1", "title" => "A TITLE", "evidence" => "e"}
            }
          ],
          {@repo, 12}
        )

      assert text =~ "A TITLE"
    end

    test "the account and the question stay on the ticket, as they were", %{gh: gh, id: id} do
      assert :ok = end_run(id, "OUTCOME_FAILED")
      body = ticket_comment(gh)
      assert body =~ "The agent's account of what it found"
      assert body =~ "secret_plan"
      refute body =~ "#run-"
    end

    test "a blocked run's question stays on the ticket", %{gh: gh, id: id} do
      assert :ok = end_run(id, "OUTCOME_BLOCKED", %{"question" => @question})
      body = ticket_comment(gh)
      assert body =~ "A question for you:"
      assert body =~ "keys.pem"
    end

    test "the reason and a review's findings are posted in full, as they were", %{gh: gh, id: id} do
      {:ok, _} = Events.append(id, event(id, 1, started()))

      {:ok, _} =
        Events.append(id, event(id, 2, finished("OUTCOME_FAILED", "gate test failed: the lines")))

      Workloads.keep_record(id, %{"outcome" => "OUTCOME_FAILED"})
      assert :ok = Tickets.ended(Workloads.get(id))

      assert ticket_comment(gh) =~ "Why: gate test failed: the lines"
    end

    test "an address that is not set to anything counts as not configured", %{gh: gh, id: id} do
      Application.put_env(:control_plane, :dashboard, url: "")
      assert :ok = end_run(id, "OUTCOME_FAILED")
      assert ticket_comment(gh) =~ "secret_plan"
    end
  end
end
