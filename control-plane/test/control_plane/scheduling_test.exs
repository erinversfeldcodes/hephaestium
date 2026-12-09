defmodule ControlPlane.SchedulingTest do
  @moduledoc """
  The order work is run in, the limit on open tickets and the reviewing slot. Claims are made
  as a worker makes them, with a device token that says how many slots it has.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{DeviceTokens, Leases, Repo, Scheduling, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"

  setup do
    previous = Application.get_env(:control_plane, :schedule)
    Application.put_env(:control_plane, :schedule, multiplier: 1.5)
    on_exit(fn -> Application.put_env(:control_plane, :schedule, previous) end)
    {:ok, %{record: token}} = DeviceTokens.issue("erinversfeldcodes", "laptop")
    %{token: token}
  end

  defp slots(token, n) do
    DeviceTokens.slots(token, n)
    DeviceTokens.seen(token)
    Repo.get!(ControlPlane.DeviceToken, token.id)
  end

  # A queued run of a ticket, made `minutes` ago.
  defp queue(number, kind \\ "implementation", minutes \\ 0) do
    document =
      workload()
      |> put_in(["approval", "approvedBy"], "erinversfeldcodes")
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Map.put("id", Ecto.UUID.generate())

    document =
      case kind do
        "implementation" -> document
        "revision" -> Map.put(document, "revision", %{"pullRequestNumber" => "1"})
        "review" -> Map.put(document, "review", %{"pullRequestNumber" => "1", "lens" => "spec"})
        other -> Map.put(document, other, %{})
      end

    {:ok, record} = Workloads.create(document)
    at = DateTime.add(DateTime.utc_now(), -minutes * 60, :second)

    Repo.update_all(from(w in Workload, where: w.id == ^record.id),
      set: [inserted_at: at, due_at: Scheduling.due(at, kind, 0, 0)]
    )

    record.id
  end

  # As production leaves a finished run: ended, and settled by the pass.
  defp finish(id, state \\ "completed"),
    do:
      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [state: state, settled_at: DateTime.utc_now()]
      )

  defp claimed(token) do
    case Leases.claim(token) do
      {:ok, workload} -> workload.id
      :none -> nil
    end
  end

  describe "the order" do
    test "a run is due its kind's patience after it was queued, sooner for what it unblocks" do
      at = ~U[2026-11-25 07:00:00Z]

      assert Scheduling.due(at, "review", 0, 0) == ~U[2026-11-25 07:01:00Z]
      assert Scheduling.due(at, "revision", 0, 0) == ~U[2026-11-25 07:15:00Z]
      assert Scheduling.due(at, "completeness", 0, 0) == ~U[2026-11-25 07:30:00Z]
      assert Scheduling.due(at, "gap", 0, 0) == ~U[2026-11-25 07:30:00Z]
      assert Scheduling.due(at, "implementation", 0, 0) == ~U[2026-11-25 11:00:00Z]
      assert Scheduling.due(at, "implementation", 1, 0) == ~U[2026-11-25 15:00:00Z]
      assert Scheduling.due(at, "implementation", 0, 7) == ~U[2026-11-25 07:30:00Z]
    end

    test "an implementation that has waited out its patience goes before newer revisions",
         %{token: token} do
      token = slots(token, 5)
      old = queue(1, "implementation", 250)
      revision = queue(2, "revision")

      assert claimed(token) == old
      assert claimed(token) == revision
    end

    test "a pinned run goes first, in the order pinned, and a recalculation leaves it there",
         %{token: token} do
      token = slots(token, 5)
      _review = queue(1, "review", 10)
      second = queue(2)
      first = queue(3)
      Repo.update_all(from(w in Workload, where: w.id == ^first), set: [pin_position: 1])
      Repo.update_all(from(w in Workload, where: w.id == ^second), set: [pin_position: 2])

      :ok = Scheduling.recalculate(@repo)

      assert claimed(token) == first
      assert claimed(token) == second
    end

    test "the ticket's failures in a row make it due later, and what it blocks sooner" do
      for state <- ["failed", "timed_out"], do: finish(queue(5), state)
      id = queue(5)

      :ok = Scheduling.recalculate(@repo)
      waited = &DateTime.diff(&1.due_at, &1.inserted_at)
      assert waited.(Workloads.get(id)) == 3 * 4 * 3600

      other = queue(6)
      :ok = Scheduling.blocks(@repo, other_ticket = 7, [6])
      _ = queue(other_ticket)
      :ok = Scheduling.recalculate(@repo)
      assert waited.(Workloads.get(other)) == 2 * 3600
    end

    test "recalculating again, or after an unrelated change, never moves a due time later" do
      for state <- ["failed", "timed_out"], do: finish(queue(5), state)
      id = queue(5)
      :ok = Scheduling.recalculate(@repo)
      first = Workloads.get(id).due_at

      :ok = Scheduling.recalculate(@repo)
      _unrelated = queue(9)
      :ok = Scheduling.blocks(@repo, 9, [])
      :ok = Scheduling.recalculate(@repo)

      assert DateTime.compare(Workloads.get(id).due_at, first) in [:lt, :eq]
    end

    test "a pinned run's due time is not written by a recalculation" do
      id = queue(5)
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [pin_position: 1])
      before = Workloads.get(id).due_at
      for state <- ["failed", "timed_out"], do: finish(queue(5), state)

      :ok = Scheduling.recalculate(@repo)

      assert Workloads.get(id).due_at == before
    end

    test "when it was given to be run is kept", %{token: token} do
      token = slots(token, 1)
      id = queue(1)

      assert claimed(token) == id
      assert %{claimed_at: %DateTime{}} = Workloads.get(id)
    end
  end

  describe "one run of a ticket waiting at a time" do
    test "a newer request replaces the queued one, and leaves a review and a running one",
         %{token: token} do
      token = slots(token, 5)
      running = queue(1)
      assert claimed(token) == running
      review = queue(1, "review")
      older = queue(1, "revision")
      newer = queue(1, "revision")

      :ok = Workloads.replace_queued(Workloads.get(newer))

      assert %{state: "cancelled", reason: "replaced by a newer request"} = Workloads.get(older)
      assert %{state: "queued"} = Workloads.get(newer)
      assert %{state: "queued"} = Workloads.get(review)
      assert %{state: "preparing"} = Workloads.get(running)
    end
  end

  describe "the board's count" do
    test "a failure that was settled waits on a person, and is counted so", %{token: token} do
      token = slots(token, 5)
      failed = queue(1)
      assert claimed(token) == failed
      finish(failed, "failed")
      going = queue(2)
      assert claimed(token) == going

      assert %{open: 2, needs_you: 1, in_flight: 1} = ControlPlane.Api.Read.Tickets.schedule()
    end
  end

  describe "two revisions asked for one ticket" do
    test "leave one queued, as the passes make them" do
      revision = fn parent ->
        %{
          "id" => Ecto.UUID.generate(),
          "repository" => Workloads.get(parent).workload["repository"],
          "ticket" => Workloads.get(parent).workload["ticket"],
          "approval" => %{"approvedBy" => "erinversfeldcodes"},
          "revision" => %{"pullRequestNumber" => "1", "attempt" => 1}
        }
      end

      first_parent = queue(7)
      second_parent = queue(7)
      finish(first_parent)
      finish(second_parent)

      Repo.update_all(from(w in Workload, where: w.id in ^[first_parent, second_parent]),
        set: [settled_at: nil]
      )

      assert {:ok, older} =
               Workloads.hand_on(Workloads.get(first_parent), revision.(first_parent))

      assert {:ok, newer} =
               Workloads.hand_on(Workloads.get(second_parent), revision.(second_parent))

      assert Workloads.get(older.id).state == "cancelled"
      assert Workloads.get(newer.id).state == "queued"
    end
  end

  describe "the local runner" do
    test "holds a new ticket at the limit as a worker's claim does" do
      Application.put_env(:control_plane, :schedule, multiplier: 0)
      id = queue(1)

      assert Workloads.claim(id) == :held
      assert Workloads.get(id).state == "queued"

      Application.put_env(:control_plane, :schedule, multiplier: 1.5)
      assert {:ok, %{claimed_at: %DateTime{}}} = Workloads.claim(id)
    end
  end

  describe "the limit on open tickets" do
    # One slot allows ceil(1.5) = 2 open tickets.
    setup %{token: token} do
      token = slots(token, 1)

      for number <- [1, 2] do
        id = queue(number, "implementation", 300)
        assert claimed(token) == id
        finish(id)
      end

      %{token: token}
    end

    test "at the limit nothing new starts, and a revision still does", %{token: token} do
      new = queue(3, "implementation", 300)
      revision = queue(1, "revision")

      assert claimed(token) == revision
      finish(revision)
      assert claimed(token) == nil
      assert Workloads.get(new).state == "queued"
      assert Scheduling.held(Workloads.get(new)) =~ "open 2/2"
    end

    test "closing one of three open frees nothing while the total is still at the limit",
         %{token: token} do
      _ahead = queue(6, "implementation", 1)
      pinned = queue(3)
      :ok = ControlPlane.Queue.move(pinned, %{"to" => "top"}, "octocat")
      assert claimed(token) == pinned, "a ticket a person moved up may start over the limit"
      finish(pinned)
      new = queue(4, "implementation", 300)

      :ok = Workloads.close_ticket(@repo, 3)

      assert claimed(token) == nil
      :ok = Workloads.close_ticket(@repo, 2)
      assert claimed(token) == new
    end

    test "a ticket that closed stops counting, whatever of it was never settled" do
      review = queue(1, "review")
      Repo.update_all(from(w in Workload, where: w.id == ^review), set: [state: "completed"])

      :ok = Workloads.close_ticket(@repo, 1)

      assert Scheduling.open_tickets() == MapSet.new([{@repo, 2}])
    end

    test "a reopened ticket counts again" do
      :ok = Workloads.close_ticket(@repo, 1)
      :ok = Workloads.reopen_ticket(@repo, 1)

      assert MapSet.member?(Scheduling.open_tickets(), {@repo, 1})
    end

    test "a person's move earlier lets that run start over the limit, and none other",
         %{token: token} do
      first = queue(3, "implementation", 3)
      second = queue(4, "implementation", 2)
      third = queue(5, "implementation", 1)

      :ok = ControlPlane.Queue.move(third, %{"up" => 1}, "octocat")

      assert claimed(token) == third
      assert claimed(token) == nil
      assert Workloads.get(first).state == "queued"
      assert Workloads.get(second).state == "queued"
    end

    test "moving a run later lets nothing start over the limit", %{token: token} do
      first = queue(3, "implementation", 3)
      _second = queue(4, "implementation", 2)

      :ok = ControlPlane.Queue.move(first, %{"to" => "bottom"}, "octocat")

      assert claimed(token) == nil
    end

    test "a ticket an open one is stuck without starts over the limit", %{token: token} do
      :ok = Scheduling.blocks(@repo, 1, [9])
      _other = queue(8, "implementation", 300)
      unblocker = queue(9)

      assert claimed(token) == unblocker
    end

    test "a bigger fleet raises the limit", %{token: token} do
      {:ok, %{record: second}} = DeviceTokens.issue("erinversfeldcodes", "desktop")
      slots(second, 2)
      new = queue(3, "implementation", 300)

      assert claimed(token) == new
    end
  end

  describe "the reviewing slot" do
    defp open_pull_request do
      id = queue(100)
      finish(id)

      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [record: %{"pullRequest" => %{"url" => "https://github.com/o/r/pull/1"}}]
      )

      id
    end

    setup do
      Application.put_env(:control_plane, :schedule, multiplier: 100)
      :ok
    end

    test "with a pull request open the last free slot takes no new implementation",
         %{token: token} do
      token = slots(token, 2)
      open_pull_request()
      first = queue(1, "implementation", 300)
      second = queue(2, "implementation", 300)

      assert claimed(token) == first
      assert claimed(token) == nil
      review = queue(3, "review")
      assert claimed(token) == review
      assert Workloads.get(second).state == "queued"
    end

    test "a run kept out of the reserved slot says so", %{token: token} do
      token = slots(token, 2)
      open_pull_request()
      first = queue(1, "implementation", 300)
      second = queue(2, "implementation", 300)
      assert claimed(token) == first

      assert Scheduling.held(Workloads.get(second)) =~ "kept for work on pull requests"
      assert Scheduling.held(Workloads.get(queue(3, "review"))) == nil
    end

    test "with none open every slot takes an implementation", %{token: token} do
      token = slots(token, 2)
      ids = for n <- 1..2, do: queue(n, "implementation", 300 - n)

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort(ids)
    end

    test "a pull request that merged reserves nothing, though its ticket is open",
         %{token: token} do
      token = slots(token, 2)
      open_pull_request()

      Repo.insert!(%ControlPlane.PullRequest{
        repository: @repo,
        number: 1,
        url: "https://github.com/o/r/pull/1",
        state: "merged",
        checks: "none",
        changed_at: DateTime.utc_now(),
        refreshed_at: DateTime.utc_now()
      })

      ids = for n <- 1..2, do: queue(n, "implementation", 300 - n)
      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort(ids)
    end

    test "one slot reserves nothing", %{token: token} do
      token = slots(token, 1)
      open_pull_request()
      new = queue(1, "implementation", 300)

      assert claimed(token) == new
    end

    test "once the last pull request closes the slot is free for new work", %{token: token} do
      token = slots(token, 2)
      open = open_pull_request()
      first = queue(1, "implementation", 300)
      assert claimed(token) == first
      second = queue(2, "implementation", 300)
      assert claimed(token) == nil

      :ok = Workloads.close_ticket(@repo, 100)
      assert Workloads.get(open).ticket_closed_at

      assert claimed(token) == second
    end

    test "when the reviewing slot's worker is lost, the next free slot takes over",
         %{token: token} do
      token = slots(token, 1)
      {:ok, %{record: second}} = DeviceTokens.issue("erinversfeldcodes", "desktop")
      slots(second, 1)
      open_pull_request()
      first = queue(1, "implementation", 300)
      assert claimed(token) == first

      Repo.update_all(from(t in ControlPlane.DeviceToken, where: t.id == ^second.id),
        set: [last_seen_at: DateTime.add(DateTime.utc_now(), -3600, :second)]
      )

      waiting = queue(2, "implementation", 300)
      assert claimed(token) == waiting, "one slot is left, and one slot reserves nothing"
    end
  end
end
