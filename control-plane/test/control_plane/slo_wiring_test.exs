defmodule ControlPlane.SloWiringTest do
  @moduledoc """
  What keeps the service levels running: the job that marks that the control plane is up, the job
  that tells a person of a burnt budget, their place in the schedule, and the settings.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query

  alias ControlPlane.{LivenessBeat, Repo, Schedule, Slo}
  alias ControlPlane.Jobs.{NoteAlive, RaiseSloNotice}

  @runtime Path.expand("../../config/runtime.exs", __DIR__)

  describe "the marks that the control plane was running" do
    test "one is written for the five minutes the job runs in, and a second in the same five minutes is the same mark" do
      LivenessBeat.note(~U[2026-12-05 12:03:10.000000Z])
      LivenessBeat.note(~U[2026-12-05 12:04:59.000000Z])
      LivenessBeat.note(~U[2026-12-05 12:05:01.000000Z])

      assert Repo.all(from b in LivenessBeat, order_by: b.at, select: b.at) == [
               ~U[2026-12-05 12:00:00.000000Z],
               ~U[2026-12-05 12:05:00.000000Z]
             ]
    end

    test "marks older than any window is read over are forgotten" do
      old = DateTime.add(DateTime.utc_now(), -130 * 86_400, :second)
      Repo.insert_all(LivenessBeat, [%{at: %{old | microsecond: {0, 6}}}])

      LivenessBeat.note()

      assert Repo.aggregate(LivenessBeat, :count) == 1
    end

    test "the job writes one" do
      assert :ok = perform_job(NoteAlive, %{})
      assert Repo.aggregate(LivenessBeat, :count) == 1
    end
  end

  describe "the schedule" do
    defp scheduled(webhooks), do: Map.new(Schedule.crontab(webhooks), fn {e, job} -> {job, e} end)

    test "marks every five minutes and looks for a burnt budget once an hour, with webhooks or without" do
      for webhooks <- [false, true] do
        schedule = scheduled(webhooks)
        assert schedule[NoteAlive] == "*/5 * * * *"
        assert ["" <> minute, "*", "*", "*", "*"] = String.split(schedule[RaiseSloNotice], " ")
        assert {_, ""} = Integer.parse(minute)

        minutes =
          for {job, expression} <- schedule,
              job != NoteAlive,
              do: hd(String.split(expression, " "))

        hourly = Enum.filter(minutes, &(&1 =~ ~r/^\d+$/))
        assert Enum.uniq(hourly) == hourly, "two hourly jobs run in the same minute"
      end
    end
  end

  describe "the settings" do
    @names ~w(HEPH_SLO_NOTICE_REPOSITORY HEPH_SLO_OBJECTIVES)

    defp read(environment) do
      previous = for name <- @names, do: {name, System.get_env(name)}

      try do
        for name <- @names, do: System.delete_env(name)
        for {name, value} <- environment, do: System.put_env(name, value)
        Config.Reader.read!(@runtime, env: :test, target: :host)[:control_plane][:slo]
      after
        for {name, value} <- previous do
          if value, do: System.put_env(name, value), else: System.delete_env(name)
        end
      end
    end

    test "nothing is raised, and the objectives are the defaults, unless a person sets them" do
      assert read([]) == nil
      assert Slo.notice_repository() == nil
      assert Slo.objectives() == Slo.defaults()
    end

    test "the repository and the objectives are read as they are written" do
      config =
        read([
          {"HEPH_SLO_NOTICE_REPOSITORY", " a/b "},
          {"HEPH_SLO_OBJECTIVES", "delivery=0.9, window_days=14"}
        ])

      assert config[:notice_repository] == "a/b"
      assert Slo.parse(config[:objectives]) == {:ok, %{delivery: 0.9, window_days: 14}}
    end

    test "a repository that is not owner/name stops the start, naming the setting" do
      for bad <- ["ab", "a/b/c", "a b/c", "-a/b", "a_b/c", "a/..", "a/b.git", "a--b/c"] do
        error = assert_raise RuntimeError, fn -> read([{"HEPH_SLO_NOTICE_REPOSITORY", bad}]) end
        assert error.message =~ "HEPH_SLO_NOTICE_REPOSITORY"
      end
    end

    test "an objective that is unknown, out of range or not a number is refused, and says which" do
      for bad <- [
            "speed=0.9",
            "delivery=2",
            "delivery=high",
            "window_days=0",
            "merge_hours=1.5",
            "delivery"
          ] do
        assert {:error, message} = Slo.parse(bad)
        assert message =~ bad |> String.split(",") |> hd()
      end
    end

    test "the control plane does not start with objectives it cannot read" do
      Application.put_env(:control_plane, :slo, objectives: "delivery=2")
      on_exit(fn -> Application.delete_env(:control_plane, :slo) end)

      error = assert_raise RuntimeError, fn -> Slo.check!() end
      assert error.message =~ "HEPH_SLO_OBJECTIVES"
    end

    test "objectives that are set replace the defaults one by one" do
      Application.put_env(:control_plane, :slo, objectives: "delivery=0.9")
      on_exit(fn -> Application.delete_env(:control_plane, :slo) end)

      assert Slo.objectives() == Map.put(Slo.defaults(), :delivery, 0.9)
    end
  end

  defp perform_job(worker, args), do: worker.perform(%Oban.Job{args: args})
end
