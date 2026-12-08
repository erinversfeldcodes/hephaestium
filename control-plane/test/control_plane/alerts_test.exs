defmodule ControlPlane.AlertsTest do
  @moduledoc """
  What is wrong with the control plane, read from what it stores and can see of itself: no worker
  for queued work, a database that refused for its quota, a disk without room, runs failing past
  their objective. Each is told to a person once for each condition and day, as a ticket, through
  the route a burnt budget uses, and nothing is told unless a repository has been named.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{
    Alerts,
    Backpressure,
    DeviceToken,
    Repo,
    NoticeClaim,
    StandInSystems,
    Ticket
  }

  alias ControlPlane.{Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @now ~U[2026-12-05 12:00:00.000000Z]

  setup do
    start_supervised!(StandInSystems)
    Backpressure.forget_quota()

    saved =
      for key <- [:systems, :slo, :runner], do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :systems, %{
      @repo => %{tracker: {ControlPlane.StandInTracker, @repo}}
    })

    Application.put_env(:control_plane, :slo, notice_repository: @repo)
    Application.put_env(:control_plane, :runner, min_free_mb: 0)

    on_exit(fn ->
      Backpressure.forget_quota()

      for {key, value} <- saved do
        case value do
          {:ok, value} -> Application.put_env(:control_plane, key, value)
          :error -> Application.delete_env(:control_plane, key)
        end
      end
    end)

    :ok
  end

  defp quota_error do
    %Postgrex.Error{
      postgres: %{
        code: :insufficient_resources,
        severity: "FATAL",
        message: "Your account or project has exceeded the quota"
      }
    }
  end

  # A `df` that says a megabyte is free, so a floor of ten thousand is not met. The tests may run
  # only a program made in the temporary directory.
  defp low_disk do
    dir = Path.join(System.tmp_dir!(), "alerts-df-#{System.unique_integer([:positive])}")
    File.mkdir_p!(dir)
    path = Path.join(dir, "df")

    File.write!(path, """
    #!/bin/sh
    echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
    echo "/dev/disk3s1 481036337 100 1024 14% /"
    """)

    File.chmod!(path, 0o755)
    on_exit(fn -> File.rm_rf(dir) end)
    Application.put_env(:control_plane, :runner, df: path, min_free_mb: 10_000)
  end

  defp queue(minutes_ago, number \\ 1) do
    {:ok, created} =
      workload()
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Map.put("id", Ecto.UUID.generate())
      |> Workloads.create()

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [inserted_at: DateTime.add(@now, -minutes_ago * 60, :second)]
    )
  end

  defp executor(seen_minutes_ago, login \\ "erinversfeldcodes") do
    Repo.insert!(%DeviceToken{
      login: login,
      name: "laptop",
      token_hash: Ecto.UUID.generate(),
      last_seen_at: DateTime.add(@now, -seen_minutes_ago * 60, :second)
    })
  end

  defp keys(now \\ @now), do: Alerts.evaluate(now) |> Enum.map(& &1.key)
  defp created, do: for({:tracker, :create_ticket, args} <- StandInSystems.calls(), do: args)

  describe "workers absent" do
    test "work queued past the wait with no executor of its approver there is an alert" do
      queue(30)
      assert "workers_absent" in keys()
    end

    test "an executor of the approver that was there lately clears it" do
      queue(30)
      executor(0)
      refute "workers_absent" in keys()
    end

    test "an executor of someone else does not stand in for the approver's" do
      queue(30)
      executor(0, "somebody-else")
      assert "workers_absent" in keys()
    end

    test "work that has waited less than the wait is not yet an alert, and no work is not one" do
      queue(5)
      refute "workers_absent" in keys()

      Repo.delete_all(Workload)
      refute "workers_absent" in keys()
    end
  end

  describe "a pull request that cannot be opened" do
    defp pushed(minutes_ago, state \\ "pushed", number \\ 20) do
      {:ok, created} =
        workload()
        |> put_in(["ticket", "number"], Integer.to_string(number))
        |> Map.put("id", Ecto.UUID.generate())
        |> Workloads.create()

      Repo.update_all(from(w in Workload, where: w.id == ^created.id),
        set: [state: state, finished_at: DateTime.add(@now, -minutes_ago * 60, :second)]
      )

      created
    end

    test "a branch pushed long ago whose pull request is still not open is an alert, and the ticket is named" do
      pushed(45)
      assert "pull_request_not_opened" in keys()

      assert [%{detail: detail}] =
               Enum.filter(Alerts.evaluate(@now), &(&1.key == "pull_request_not_opened"))

      assert detail =~ "#20"
    end

    test "a branch pushed a moment ago, and one whose pull request is open, are not" do
      pushed(5)
      pushed(120, "completed", 21)
      refute "pull_request_not_opened" in keys()
    end

    test "a pull request claimed for opening and not finished is waiting too" do
      pushed(45, "opening")
      assert "pull_request_not_opened" in keys()
    end

    test "it is told as a ticket like the others, once a day" do
      pushed(45)
      StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 73}})

      assert {:raised, "73", ["pull_request_not_opened"]} = Alerts.Notice.raise_true(@now)
      assert [[@repo, _title, body]] = created()
      assert body =~ "docs/runbooks/pull-request-not-opened.md"
      assert Alerts.Notice.raise_true(DateTime.add(@now, 3600, :second)) == :none
    end
  end

  describe "database quota" do
    test "a refusal for the quota, seen lately, is an alert, and an ordinary failure is not" do
      Backpressure.failed(%DBConnection.ConnectionError{message: "connection not available"})
      refute "database_quota" in keys()

      Backpressure.failed(quota_error())
      assert "database_quota" in keys(DateTime.utc_now())
    end

    test "the words Neon gives for an exceeded quota are read as a quota refusal" do
      error = %Postgrex.Error{
        postgres: %{
          code: :internal_error,
          message: "Your account or project has exceeded the quota"
        }
      }

      assert Backpressure.quota_refused?(error)
      refute Backpressure.quota_refused?(%Postgrex.Error{postgres: %{code: :unique_violation}})
    end

    test "it is remembered through the success that follows, and forgotten after the memory runs out" do
      Backpressure.failed(quota_error())
      Backpressure.succeeded()
      assert "database_quota" in keys(DateTime.utc_now())

      refute "database_quota" in keys(DateTime.add(DateTime.utc_now(), 7 * 3600, :second))
    end
  end

  describe "disk" do
    test "less free space than the floor is an alert, and a floor of zero turns it off" do
      low_disk()
      assert "disk" in keys()

      Application.put_env(:control_plane, :runner, min_free_mb: 0)
      refute "disk" in keys()
    end
  end

  describe "a worker's disk" do
    defp token(name, attrs) do
      {:ok, %{record: record}} = ControlPlane.DeviceTokens.issue("erinversfeldcodes", name)
      {:ok, record} = Repo.update(Ecto.Changeset.change(record, attrs))
      record
    end

    test "a worker that said it is refusing claims for want of disk is an alert that names it and its space" do
      refute "disk" in keys()

      token("laptop", %{
        disk_refusing: true,
        disk_free_bytes: 1_000_000_000,
        disk_floor_bytes: 5_000_000_000,
        disk_reported_at: @now
      })

      assert [%{key: "disk", detail: detail}] = Alerts.evaluate(@now)
      assert detail =~ "laptop"
      assert detail =~ "1000 MB free"
      assert detail =~ "5000 MB"
    end

    test "a worker that said it claims again, or one that was revoked, is not" do
      token("fine", %{
        disk_refusing: false,
        disk_free_bytes: 9_000_000_000,
        disk_floor_bytes: 5_000_000_000,
        disk_reported_at: @now
      })

      token("gone", %{
        disk_refusing: true,
        disk_free_bytes: 1,
        disk_floor_bytes: 2,
        disk_reported_at: @now,
        revoked_at: @now
      })

      refute "disk" in keys()
    end

    test "the workers are named in the order of their names, whatever order they said it in" do
      for name <- ["c-laptop", "a-laptop", "b-laptop"] do
        token(name, %{
          disk_refusing: true,
          disk_free_bytes: 1_000_000_000,
          disk_floor_bytes: 5_000_000_000,
          disk_reported_at: @now
        })
      end

      assert [%{detail: detail}] = Alerts.evaluate(@now)

      assert [_, _, _] = String.split(detail, "; ")
      assert detail =~ ~r/a-laptop.*b-laptop.*c-laptop/
    end

    test "a worker's disk and the control plane's own are said together" do
      low_disk()

      token("laptop", %{
        disk_refusing: true,
        disk_free_bytes: 1_000_000_000,
        disk_floor_bytes: 5_000_000_000,
        disk_reported_at: @now
      })

      assert [%{detail: detail}] = Alerts.evaluate(@now)
      assert detail =~ "laptop"
      assert detail =~ "1 MB free"
    end
  end

  describe "runs failing" do
    test "failing past the delivery objective is an alert" do
      for n <- 1..12 do
        {:ok, created} =
          workload()
          |> put_in(["ticket", "number"], Integer.to_string(n))
          |> Map.put("id", Ecto.UUID.generate())
          |> Workloads.create()

        started = DateTime.add(@now, -5 * 3600, :second)

        Repo.update_all(from(w in Workload, where: w.id == ^created.id),
          set: [
            state: if(n <= 6, do: "failed", else: "completed"),
            started_at: started,
            finished_at: DateTime.add(started, 600, :second)
          ]
        )
      end

      assert "runs_failing" in keys()
    end
  end

  describe "what is known" do
    test "every alert has a runbook in the repository, and the one that cannot see itself is named" do
      for key <- Alerts.keys() do
        assert File.exists?(
                 Path.expand(
                   "../../../docs/runbooks/#{String.replace(key, "_", "-")}.md",
                   __DIR__
                 )
               ),
               "#{key} has no runbook"
      end

      assert "control_plane_down" in Alerts.keys()
      refute "control_plane_down" in keys()
    end
  end

  describe "telling a person" do
    test "a newly true alert is a ticket naming the alert and its runbook, and the same alert is not told again that day" do
      queue(30)
      StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 71}})

      assert {:raised, "71", ["workers_absent"]} = Alerts.Notice.raise_true(@now)
      assert [[@repo, title, body]] = created()
      assert title =~ "Workers absent"
      assert body =~ "docs/runbooks/workers-absent.md"
      assert Repo.get_by(NoticeClaim, subject: "alert:workers_absent").ticket == "71"

      assert Alerts.Notice.raise_true(DateTime.add(@now, 3600, :second)) == :none
      assert length(created()) == 1

      assert {:raised, _, _} = Alerts.Notice.raise_true(DateTime.add(@now, 86_400, :second))
      assert length(created()) == 2
    end

    test "two alerts true at once are one ticket" do
      queue(30)
      low_disk()
      StandInSystems.answer(:tracker, :create_ticket, {:ok, %Ticket{key: 72}})

      assert {:raised, "72", keys} = Alerts.Notice.raise_true(@now)
      assert Enum.sort(keys) == ["disk", "workers_absent"]
      assert length(created()) == 1
    end

    test "a ticket that could not be made leaves nothing claimed, so the next pass tries again" do
      queue(30)
      StandInSystems.answer(:tracker, :create_ticket, {:error, "GitHub said no"})

      assert Alerts.Notice.raise_true(@now) == {:error, "GitHub said no"}
      assert Repo.all(NoticeClaim) == []
    end

    test "nothing is raised, and nothing is evaluated for the purpose, until a repository is named" do
      Application.put_env(:control_plane, :slo, [])
      queue(30)
      assert Alerts.Notice.raise_true(@now) == :off
      assert created() == []
    end

    test "a burnt delivery budget is not told here, since the budget notice tells it" do
      assert Alerts.told_here?("runs_failing") == false
      assert Alerts.told_here?("workers_absent")
    end
  end
end
