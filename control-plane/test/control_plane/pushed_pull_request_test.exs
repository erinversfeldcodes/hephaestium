defmodule ControlPlane.PushedPullRequestTest do
  use ControlPlane.DataCase

  import ControlPlane.Contention

  import ControlPlane.Fixtures

  alias ControlPlane.{Events, Settle, StandInGitHub, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  # The contract's own valid record and event for this ending, read from the files.
  @cases Path.expand("../../../cases/runtime", __DIR__)
  @record @cases
          |> Path.join("RunRecord/valid/pushed-without-a-pull-request.json")
          |> File.read!()
          |> Jason.decode!()
  @ending @cases
          |> Path.join("Event/valid/finished-pushed-without-pull-request.json")
          |> File.read!()
          |> Jason.decode!()
  @written %{"pushedBranch" => @record["pushedBranch"]}
  @branch @written["pushedBranch"]["branch"]
  @list "repos/#{@repo}/pulls?state=all&head=erinversfeldcodes:#{@branch}&sort=created&direction=desc&per_page=100"
  @create "repos/#{@repo}/pulls"

  setup do
    gh = StandInGitHub.install_for_test("pushed")

    {:ok, record} = Workloads.create(workload())
    id = record.id
    {:ok, _} = Events.append(id, event(id, 1, started()))

    {:ok, _} =
      Events.append(
        id,
        event(id, 2, Map.take(@ending, ["finished"]))
      )

    Workloads.keep_record(id, @written)

    StandInGitHub.respond(gh, @list, [])
    %{gh: gh, id: id}
  end

  defp pulls_opened(gh), do: Enum.filter(StandInGitHub.writes(gh), &(elem(&1, 1) == @create))

  # The ticket is told the workload completed, as for any run that opened its pull request.
  defp comments(gh),
    do:
      Enum.filter(
        StandInGitHub.writes(gh),
        &String.ends_with?(elem(&1, 1), "/issues/12/comments")
      )

  test "a run that ended with its branch pushed is kept, not failed", %{id: id} do
    assert %{state: "pushed"} = Workloads.get(id)
  end

  test "the next pass opens the pull request once and completes the workload", %{gh: gh, id: id} do
    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    assert [%{result: :ok}] = Settle.open_pending()

    assert %{state: "completed", record: %{"pullRequest" => pull}} = Workloads.get(id)
    assert pull["url"] == "https://github.com/#{@repo}/pull/52"
    assert pull["headBranch"] == @branch

    # A second pass finds nothing waiting, so no second request is made.
    assert [] = Settle.open_pending()
    assert [{"POST", @create, _}] = pulls_opened(gh)
    assert [_] = comments(gh)
  end

  test "a ticket that has closed since gets no pull request", %{gh: gh, id: id} do
    # What the pass for closed tickets does when it finds one closed.
    :ok = Workloads.settle_ticket(@repo, 12)

    assert [] = Settle.open_pending()
    assert pulls_opened(gh) == []
    assert %{state: "pushed"} = Workloads.get(id)
  end

  test "the pull request is opened from the title and body the executor kept", %{gh: gh} do
    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    assert [%{result: :ok}] = Settle.open_pending()
    assert [{"POST", @create, sent}] = pulls_opened(gh)
    assert inspect(sent) =~ @written["pushedBranch"]["title"]
  end

  # Two passes on two real connections, outside the test's own transaction, because a claim
  # is only seen by another connection.
  test "a pass that finds another pass opening the pull request leaves it alone", %{id: id} do
    alias Ecto.Adapters.SQL.Sandbox
    parent = self()

    # The row is written outside the test's transaction, since the other connections must see it.
    # It is removed whenever the test ends, and the cleanup is set before the row is made, so a
    # failure on the way leaves nothing behind.
    committed = Ecto.UUID.generate()

    on_exit(fn ->
      Sandbox.unboxed_run(ControlPlane.Repo, fn ->
        ControlPlane.Repo.query!("DELETE FROM workloads WHERE id = $1", [
          Ecto.UUID.dump!(committed)
        ])
      end)
    end)

    Sandbox.unboxed_run(ControlPlane.Repo, fn ->
      {:ok, record} = Workloads.create(workload(committed))
      import Ecto.Query

      ControlPlane.Repo.update_all(
        from(w in ControlPlane.Workload, where: w.id == ^record.id),
        set: [state: "pushed"]
      )

      Workloads.keep_record(record.id, @written)
    end)

    first =
      Task.async(fn ->
        Sandbox.unboxed_run(ControlPlane.Repo, fn ->
          Workloads.finish_pushed(committed, fn _workload ->
            send(parent, {:opening, self()})

            receive do
              :go -> {:ok, %{"url" => "https://github.com/#{@repo}/pull/1", "number" => 1}}
            end
          end)
        end)
      end)

    assert_receive {:opening, opener}, 30_000

    second =
      Task.async(fn ->
        Sandbox.unboxed_run(ControlPlane.Repo, fn ->
          Workloads.finish_pushed(committed, fn _ ->
            send(parent, :opened_twice)
            {:error, "should not be called"}
          end)
        end)
      end)

    assert Task.await(second, 30_000) == :not_waiting
    refute_received :opened_twice

    send(opener, :go)
    assert Task.await(first, 30_000) == :ok
    refute id == committed
  end

  test "a pull request opened by a later pass is taken up by the settle pass", %{gh: gh, id: id} do
    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    assert [%{result: :ok}] = Settle.open_pending()
    assert %{state: "completed"} = Workloads.get(id)
    # Completed with a pull request, it is now what the settle pass picks up.
    assert [%{id: ^id}] = Workloads.awaiting_settlement()
  end

  test "a pass the host refuses leaves the workload for the next one", %{gh: gh, id: id} do
    StandInGitHub.fail_write(gh, "POST", @create, "gh: Server Error (HTTP 502)")
    assert [%{result: {:error, _}}] = Settle.open_pending()
    assert %{state: "pushed"} = Workloads.get(id)
  end

  test "a pull request already open for the branch is taken, not opened again", %{gh: gh, id: id} do
    StandInGitHub.respond(gh, @list, [
      %{"html_url" => "https://github.com/#{@repo}/pull/9", "number" => 9}
    ])

    assert [%{result: :ok}] = Settle.open_pending()
    assert %{record: %{"pullRequest" => %{"number" => 9}}} = Workloads.get(id)
    assert pulls_opened(gh) == []
  end

  describe "a pull request that ended before the pass that looked for it" do
    @pull "repos/#{@repo}/pulls/9"
    @found_url "https://github.com/#{@repo}/pull/9"

    defp found(gh, state, merged) do
      StandInGitHub.respond(gh, @list, [
        %{"html_url" => @found_url, "number" => 9, "state" => state}
      ])

      StandInGitHub.respond(gh, @pull, %{
        "state" => state,
        "merged" => merged,
        "head" => %{"sha" => "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"},
        "base" => %{"ref" => "main"}
      })
    end

    test "one merged meanwhile is recorded, opens no second, and the run settles as done",
         %{gh: gh, id: id} do
      found(gh, "closed", true)

      assert [%{result: :ok}] = Settle.open_pending()

      assert %{state: "completed", record: %{"pullRequest" => %{"number" => 9}}} =
               Workloads.get(id)

      assert pulls_opened(gh) == []

      assert %{result: :done} = Enum.find(Settle.run(), &(&1.workload_id == id))
      assert Workloads.get(id).settled_at
    end

    test "one closed meanwhile is recorded, opens no second, and the run is abandoned",
         %{gh: gh, id: id} do
      found(gh, "closed", false)

      assert [%{result: :ok}] = Settle.open_pending()
      assert %{record: %{"pullRequest" => %{"number" => 9}}} = Workloads.get(id)
      assert pulls_opened(gh) == []

      assert %{result: :abandoned} = Enum.find(Settle.run(), &(&1.workload_id == id))
      assert [] = Settle.open_pending()
      assert pulls_opened(gh) == []
    end
  end

  test "a claim a stopped control plane left is released when the next one starts", %{id: id} do
    import Ecto.Query
    past = DateTime.add(DateTime.utc_now(), -60, :second)

    ControlPlane.Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^id),
      set: [state: "opening", updated_at: past]
    )

    assert [] = Settle.open_pending()
    assert 1 = ControlPlane.Recovery.release_claims(DateTime.utc_now())
    assert %{state: "pushed"} = Workloads.get(id)
  end

  # The reason said why the pull request was not open. Kept, it reads to the next attempt as
  # the lenses having refused the run.
  test "a pull request opened late leaves no reason, and nothing for the next attempt to be told",
       %{gh: gh, id: id} do
    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    assert [%{result: :ok}] = Settle.open_pending()

    assert %{state: "completed", reason: nil} = Workloads.get(id)
    assert ControlPlane.EarlierAttempts.add(%{}, @repo, 12) == %{}
  end

  test "a failure while keeping the opened pull request releases the claim", %{id: id} do
    # What cannot be stored as JSON fails the update that follows the call.
    unstorable = fn _ -> {:ok, %{"url" => self()}} end

    assert {:error, _} = Workloads.finish_pushed(id, unstorable)
    assert %{state: "pushed"} = Workloads.get(id)
  end

  test "a pull request that cannot be opened is logged", %{gh: gh, id: id} do
    StandInGitHub.fail_write(gh, "POST", @create, "gh: Validation Failed (HTTP 422)")

    log = ExUnit.CaptureLog.capture_log(fn -> Settle.open_pending() end)

    assert log =~ "could not open the pull request of #{id}"
    assert log =~ "Validation Failed"
  end

  test "an evaluation made later does not hide the pushed branch", %{id: id} do
    for kind <- ["completeness", "gap"] do
      document =
        workload()
        |> Map.put(kind, %{})

      ControlPlane.Repo.insert!(%ControlPlane.Workload{
        id: document["id"],
        repository: @repo,
        ticket_number: 12,
        state: "completed",
        workload: document,
        inserted_at: DateTime.add(DateTime.utc_now(), 60, :second)
      })
    end

    assert %{id: ^id} = Workloads.unopened_pull_request(@repo, 12)
  end

  # Both callers are stopped at the row before either has claimed it, so one that read the
  # state and then changed it would let both through.
  test "of two passes claiming at the same moment, one opens it" do
    assert_one_of_two(
      fn -> pushed_row() end,
      fn id, parent ->
        Workloads.finish_pushed(id, fn _ ->
          send(parent, :opened)
          {:ok, %{"url" => "https://github.com/#{@repo}/pull/1", "number" => 1}}
        end)
      end
    )

    assert_received :opened
    refute_received :opened
  end

  defp pushed_row do
    {:ok, record} = Workloads.create(workload())
    import Ecto.Query

    ControlPlane.Repo.update_all(
      from(w in ControlPlane.Workload, where: w.id == ^record.id),
      set: [state: "pushed"]
    )

    Workloads.keep_record(record.id, @written)
    record.id
  end

  test "the pull request is opened with exactly the branch, base, title and body kept",
       %{gh: gh} do
    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/52",
      "number" => 52
    })

    assert [%{result: :ok}] = Settle.open_pending()

    assert [{"POST", @create, sent}] = pulls_opened(gh)

    assert Enum.sort(sent) ==
             Enum.sort([
               "head=#{@branch}",
               "base=#{workload()["repository"]["baseBranch"]}",
               "title=#{@written["pushedBranch"]["title"]}",
               "body=#{@written["pushedBranch"]["body"]}"
             ])
  end

  # A claim made since this control plane started is its own, and is still being worked.
  test "releasing claims at start leaves one made since", %{id: id} do
    import Ecto.Query
    started = DateTime.utc_now()

    ControlPlane.Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^id),
      set: [state: "opening", updated_at: DateTime.add(started, 5, :second)]
    )

    assert 0 = ControlPlane.Recovery.release_claims(started)
    assert %{state: "opening"} = Workloads.get(id)
  end
end
