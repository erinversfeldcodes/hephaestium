defmodule ControlPlane.SoakTest do
  @moduledoc """
  The soak report: what a stretch of unattended running of the configured number of slots shows,
  read from what the control plane kept. A run of parallel work is safe when, over a day, no two
  runs collided over what they share, no run was lost, and no person had to step in (#471).
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Repo, Soak, Workload, Workloads}

  @from ~U[2026-12-02 00:00:00Z]
  @to ~U[2026-12-03 00:00:00Z]

  # A workload of this ticket that ran from `start` for `minutes`, and ended as `state`.
  defp ran(ticket, start_hour, minutes, state \\ "completed", reason \\ nil) do
    {:ok, created} =
      workload()
      |> put_in(["ticket", "number"], Integer.to_string(ticket))
      |> Map.put("id", Ecto.UUID.generate())
      |> Workloads.create()

    started = DateTime.add(@from, start_hour * 3600, :second)

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: state,
        reason: reason,
        started_at: started,
        finished_at: DateTime.add(started, minutes * 60, :second),
        inserted_at: started
      ]
    )

    created.id
  end

  defp report(slots \\ 2), do: Soak.report(@from, @to, slots)

  describe "a day that went well" do
    test "passes, and says how many runs, and the most at once" do
      ran(1, 1, 120)
      ran(2, 1, 60)
      ran(3, 5, 30)

      report = report()

      assert report.window_hours == 24
      assert report.runs == 3
      assert report.most_at_once == 2
      assert report.collisions == []
      assert report.losses == []
      assert report.interventions == []
      assert report.passes
    end
  end

  describe "what it counts against" do
    test "a run that collided over a branch, a database, a workspace or the disk" do
      for reason <- [
            "could not push heph/12-x: non-fast-forward",
            "the workspace /x/work/1 already exists, and a workspace is never reused",
            "database \"run_1\" already exists",
            "No space left on device"
          ] do
        ran(9, 1, 5, "failed", reason)
      end

      report = report()

      assert length(report.collisions) == 4
      refute report.passes
      assert Enum.any?(report.why, &(&1 =~ "collided"))
    end

    test "a run that timed out over what it shares counts as one that failed over it" do
      ran(1, 1, 5, "timed_out", "database \"run_1\" already exists while it waited")

      assert length(report().collisions) == 1
    end

    test "a day in which most runs failed does not pass because none failed over a collision" do
      for ticket <- 1..4, do: ran(ticket, 1, 30, "failed", "gate test failed")
      ran(5, 1, 30)

      report = report(2)

      refute report.passes
      assert Enum.any?(report.why, &(&1 =~ "ended well"))
    end

    test "a run lost when its executor or the control plane stopped" do
      ran(
        1,
        1,
        5,
        "failed",
        "the executor was lost, and the workload has been put back 2 times already"
      )

      ran(2, 1, 5, "failed", "the control plane stopped while this ran, so the run was lost")

      report = report()

      assert length(report.losses) == 2
      refute report.passes
    end

    test "a run put back on the queue after its executor was lost, though it then finished" do
      id = ran(1, 1, 30)

      {:ok, %{record: token}} = ControlPlane.DeviceTokens.issue("octocat", "laptop")

      Repo.insert!(%ControlPlane.WorkloadLease{
        workload_id: id,
        token_id: token.id,
        requeues: 1,
        active: false
      })

      assert [%{workload: ^id}] = report().losses
    end

    test "a person moving the queue, cancelling a run or starting a ticket again" do
      ran(1, 1, 5, "cancelled", "cancelled by octocat")
      id = ran(2, 2, 5)
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [local_resumes: 1])

      Repo.query!(
        "INSERT INTO queue_moves (workload_id, login, from_position, to_position, moved_at) VALUES ($1, 'octocat', 3, 1, $2)",
        [Ecto.UUID.dump!(Ecto.UUID.generate()), @from]
      )

      kinds = report().interventions |> Enum.map(& &1.kind) |> Enum.sort()

      assert kinds == ["cancelled", "moved", "resumed"]
    end

    test "work outside the window is not counted" do
      ran(1, -72, 1, "failed", "database \"x\" already exists")

      assert report().collisions == []
    end
  end

  describe "whether it counts as the day the slots were tried" do
    test "a window shorter than a day does not pass, however quiet" do
      ran(1, 1, 60)
      ran(2, 1, 60)

      short = Soak.report(@from, DateTime.add(@from, 6 * 3600, :second), 2)

      refute short.passes
      assert Enum.any?(short.why, &(&1 =~ "a day"))
    end

    test "fewer runs at once than the slots asked about does not pass" do
      ran(1, 1, 60)
      ran(2, 5, 60)

      report = report(2)

      assert report.most_at_once == 1
      refute report.passes
      assert Enum.any?(report.why, &(&1 =~ "at once"))
    end

    test "no runs at all does not pass" do
      refute report().passes
    end
  end

  describe "raising the parallelism only once a soak has passed" do
    setup do
      previous = Application.get_env(:control_plane, :parallelism)
      on_exit(fn -> Application.put_env(:control_plane, :parallelism, previous) end)
      {:ok, %{record: token}} = ControlPlane.DeviceTokens.issue("octocat", "laptop")
      %{token: token}
    end

    test "a worker declaring more slots than a soak has proved is counted at what was proved",
         %{token: token} do
      Application.put_env(:control_plane, :parallelism, proven: 2)

      :ok = ControlPlane.DeviceTokens.slots(token, 6)

      assert Repo.get!(ControlPlane.DeviceToken, token.id).slots == 2
    end

    test "one that declares what was proved, or less, is counted as declared", %{token: token} do
      Application.put_env(:control_plane, :parallelism, proven: 4)

      :ok = ControlPlane.DeviceTokens.slots(token, 3)

      assert Repo.get!(ControlPlane.DeviceToken, token.id).slots == 3
    end

    test "with no proven number set, nothing is held back", %{token: token} do
      Application.delete_env(:control_plane, :parallelism)

      :ok = ControlPlane.DeviceTokens.slots(token, 6)

      assert Repo.get!(ControlPlane.DeviceToken, token.id).slots == 6
    end
  end
end
