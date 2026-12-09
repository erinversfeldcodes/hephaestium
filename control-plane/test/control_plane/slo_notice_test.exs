defmodule ControlPlane.SloNoticeTest do
  @moduledoc """
  A burnt budget is told to a person once, as a ticket in the repository a setting names, and says
  what to look at. It is told once for each budget and window: a job that runs again, or fails and
  runs again, never tells it twice. Nothing is raised unless a person has named where.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{
    LivenessBeat,
    Repo,
    NoticeClaim,
    StandInSystems,
    Ticket,
    Workload,
    Workloads
  }

  alias ControlPlane.Notices
  alias ControlPlane.Slo.Notice

  @repo "erinversfeldcodes/gazebolang"
  @now ~U[2026-12-05 12:00:00.000000Z]

  setup do
    start_supervised!(StandInSystems)

    saved = for key <- [:systems, :slo], do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :systems, %{
      @repo => %{tracker: {ControlPlane.StandInTracker, @repo}}
    })

    Application.put_env(:control_plane, :slo,
      notice_repository: @repo,
      objectives: "window_days=14"
    )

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

  # Twelve change runs that ended, `failed` of them failing, which burns the delivery budget when
  # more than two fail.
  defp runs(failed) do
    for n <- 1..12 do
      {:ok, created} =
        workload()
        |> put_in(["ticket", "number"], Integer.to_string(n))
        |> Map.put("id", Ecto.UUID.generate())
        |> Workloads.create()

      started = DateTime.add(@now, -5 * 3600, :second)

      Repo.update_all(from(w in Workload, where: w.id == ^created.id),
        set: [
          state: if(n <= failed, do: "failed", else: "completed"),
          reason: "SECRET agent words that must not be in a notice",
          started_at: started,
          finished_at: DateTime.add(started, 600, :second)
        ]
      )
    end
  end

  defp created, do: for({:tracker, :create_ticket, args} <- StandInSystems.calls(), do: args)

  test "nothing is raised, and nothing is read, until a repository is named" do
    Application.put_env(:control_plane, :slo, [])
    runs(6)

    assert Notice.raise_burnt(@now) == :off
    assert created() == []
  end

  test "nothing is raised while every budget holds" do
    runs(1)
    assert Notice.raise_burnt(@now) == :none
    assert created() == []
  end

  test "a burnt budget is raised once as a ticket that says what it is and what to look at" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 91}})

    assert {:raised, "91", ["delivery", "waste"]} = Notice.raise_burnt(@now)

    assert [[@repo, title, body]] = created()
    # Half the runs failing burns two budgets at once, and that is one notice.
    assert title =~ "Runs delivering"
    assert title =~ "Worker time wasted"
    assert body =~ "At least 80% of those runs deliver"
    assert body =~ "6 runs failed"
    assert body =~ "Health"
    # What an agent or a run said is read behind the login, never copied into a ticket.
    refute body =~ "SECRET"
    assert Repo.get_by(NoticeClaim, subject: "delivery").ticket == "91"
  end

  test "the same budget in the same window is not raised again, by this job or a second one" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 91}})

    assert {:raised, _, _} = Notice.raise_burnt(@now)
    assert Notice.raise_burnt(DateTime.add(@now, 3600, :second)) == :none
    assert Notice.raise_burnt(DateTime.add(@now, 2 * 3600, :second)) == :none
    assert length(created()) == 1
  end

  test "a budget still burnt in the next window is told again, since a person has had a window to act" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 91}})

    assert {:raised, _, _} = Notice.raise_burnt(@now)

    # The runs fall inside a window of fourteen days from the later moment too.
    later = DateTime.add(@now, 14 * 86_400, :second)
    Repo.update_all(Workload, set: [started_at: DateTime.add(later, -5 * 3600, :second)])
    Repo.update_all(Workload, set: [finished_at: DateTime.add(later, -5 * 3600 + 600, :second)])

    # The budgets told of in the first window are told again, and not only ones that burnt since.
    assert {:raised, _, keys} = Notice.raise_burnt(later)
    assert "delivery" in keys and "waste" in keys
    assert length(created()) == 2
  end

  test "a notice that could not be raised leaves nothing claimed, so the next run tries again" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:error, "GitHub said no"})

    assert Notice.raise_burnt(@now) == {:error, "GitHub said no"}
    assert Repo.all(NoticeClaim) == []

    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 92}})
    assert {:raised, "92", _} = Notice.raise_burnt(@now)
  end

  test "a budget burnt later in the window is raised on its own, and the one already told is not repeated" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 91}})
    assert {:raised, "91", ["delivery", "waste"]} = Notice.raise_burnt(@now)

    # Two days of marks, with a third of them missing: availability burns.
    for n <- 0..575, rem(n, 3) != 0 do
      LivenessBeat.note(DateTime.add(@now, -172_800 + n * 300, :second))
    end

    assert {:raised, "91", ["availability"]} = Notice.raise_burnt(@now)
    assert length(created()) == 2
  end

  describe "the claim to tell a notice" do
    test "is held by one caller, and a second is refused, until the notice is released" do
      assert NoticeClaim.claim("delivery", 7)
      refute NoticeClaim.claim("delivery", 7)
      assert NoticeClaim.claim("delivery", 8), "another window is another claim"
      assert NoticeClaim.claim("waste", 7), "another budget is another claim"

      NoticeClaim.release("delivery", 7)
      assert NoticeClaim.claim("delivery", 7)
      refute NoticeClaim.claim("delivery", 8), "giving up one window leaves the others claimed"
      refute NoticeClaim.claim("waste", 7), "and the other budgets"
    end

    test "that was made and never completed, because its caller died, is taken over after a while" do
      assert NoticeClaim.claim("delivery", 7)

      refute NoticeClaim.claim("delivery", 7, DateTime.add(DateTime.utc_now(), 60, :second)),
             "a caller a minute in is still at it"

      later = DateTime.add(DateTime.utc_now(), 3600, :second)
      assert NoticeClaim.claim("delivery", 7, later)
      refute NoticeClaim.claim("delivery", 7, later), "and only one caller takes it over"

      refute NoticeClaim.claim("delivery", 7, DateTime.add(later, 60, :second)),
             "a take-over is itself a caller at it, not taken over a minute on"
    end

    test "that was completed with a ticket is never taken over" do
      assert NoticeClaim.claim("delivery", 7)
      NoticeClaim.raised("delivery", 7, "91")

      refute NoticeClaim.claim("delivery", 7, DateTime.add(DateTime.utc_now(), 86_400, :second))
    end

    test "that was completed for one window leaves another window's claim to be taken over" do
      assert NoticeClaim.claim("delivery", 7)
      assert NoticeClaim.claim("delivery", 8)
      NoticeClaim.raised("delivery", 7, "91")

      later = DateTime.add(DateTime.utc_now(), 3600, :second)
      refute NoticeClaim.claim("delivery", 7, later)
      assert NoticeClaim.claim("delivery", 8, later), "a ticket is the ticket of its own window"
    end

    test "is held by exactly one of callers that claim at the same moment" do
      claims =
        1..8
        |> Task.async_stream(fn _ -> NoticeClaim.claim("delivery", 7) end, max_concurrency: 8)
        |> Enum.map(fn {:ok, claimed} -> claimed end)

      assert Enum.count(claims, & &1) == 1
    end
  end

  test "a claim that cannot be taken gives back the ones taken before it, so none is left to silence the notice" do
    assert {:error, message} =
             Notices.tell(@repo, 1, [%{key: "delivery"}, %{key: "waste\0"}], "", fn _ ->
               flunk("no ticket is made when a claim could not be taken")
             end)

    assert is_binary(message)
    assert Repo.all(NoticeClaim) == []
  end

  test "a crash between the claim and the ticket gives the claims back, so the next run tells it" do
    runs(6)
    StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 91}})

    assert {:error, message} =
             Notices.tell(@repo, 1, [%{key: "delivery"}], "", fn _ ->
               raise "the body could not be made"
             end)

    assert message =~ "the body could not be made"
    assert Repo.all(NoticeClaim) == []

    assert {:raised, "91", ["delivery"]} =
             Notices.tell(@repo, 1, [%{key: "delivery"}], "", fn _ -> {"title", "body"} end)
  end
end
