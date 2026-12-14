defmodule ControlPlane.StalledNoteTest do
  @moduledoc """
  A stalled ticket is told once on the ticket, however many passes find it so, and the clearing is
  told once when something happens. The tracker is a stand-in: this proves what the control plane
  asks of it, not what GitHub shows.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query, only: [from: 2]

  alias ControlPlane.{
    DeviceToken,
    DeviceTokens,
    Fixtures,
    Repo,
    StalledNotes,
    StandInSystems,
    Workload,
    Workloads
  }

  @repo "erinversfeldcodes/gazebolang"

  setup do
    start_supervised!(StandInSystems)
    StandInSystems.answer(:tracker, :comment_on_ticket, :ok)
    saved = for key <- [:systems, :intake], do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :systems, %{
      @repo => %{
        tracker: {ControlPlane.StandInTracker, @repo},
        code_host: {ControlPlane.StandInCodeHost, @repo}
      }
    })

    Application.put_env(:control_plane, :intake, repositories: [@repo])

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

  defp ago(minutes), do: DateTime.add(DateTime.utc_now(), -minutes * 60, :second)

  defp queued(number, minutes) do
    id = Ecto.UUID.generate()

    {:ok, _} =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Map.put("approval", %{"approvedBy" => "octocat"})
      |> Workloads.create()

    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [state: "queued", inserted_at: ago(minutes)]
    )

    id
  end

  defp worker do
    {:ok, %{record: record}} = DeviceTokens.issue("octocat", "laptop")

    Repo.update_all(from(t in DeviceToken, where: t.id == ^record.id),
      set: [last_seen_at: DateTime.add(DateTime.utc_now(), -10, :second)]
    )

    record
  end

  defp comments do
    for {:tracker, :comment_on_ticket, [_repo, _key, body]} <- StandInSystems.calls(), do: body
  end

  test "a stalled ticket is told once on the ticket, and not again by the next passes" do
    queued(1, 120)
    worker()

    assert StalledNotes.run() == %{noted: 1, cleared: 0}
    assert StalledNotes.run() == %{noted: 0, cleared: 0}
    assert StalledNotes.run() == %{noted: 0, cleared: 0}

    assert [body] = comments()
    assert body =~ "nothing has happened"
    assert body =~ "a worker to claim it"
  end

  test "the note names the figures when the only worker is refusing for disk" do
    queued(2, 120)
    DeviceTokens.disk(worker(), true, 4_100_000_000, 5_000_000_000)

    StalledNotes.run()

    assert [body] = comments()
    assert body =~ "no worker is claiming: free disk is 4.1 GB, the floor is 5 GB"
  end

  test "a ticket that is not stalled is not told" do
    queued(3, 10)
    worker()

    assert StalledNotes.run() == %{noted: 0, cleared: 0}
    assert comments() == []
  end

  test "the clearing is told once when something happens, and the finding is not left standing" do
    id = queued(4, 120)
    worker()
    StalledNotes.run()

    # The worker claims it: that is something happening.
    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [state: "running", claimed_at: DateTime.utc_now()]
    )

    assert StalledNotes.run() == %{noted: 0, cleared: 1}
    assert StalledNotes.run() == %{noted: 0, cleared: 0}

    assert [_noted, cleared] = comments()
    assert cleared =~ "is moving again"
  end

  test "a note whose comment could not be made is made by the next pass" do
    queued(5, 120)
    worker()
    StandInSystems.answer(:tracker, :comment_on_ticket, {:error, "unavailable"})

    assert StalledNotes.run() == %{noted: 0, cleared: 0}

    StandInSystems.answer(:tracker, :comment_on_ticket, :ok)
    assert StalledNotes.run() == %{noted: 1, cleared: 0}
  end

  test "the job runs the notes and is on the schedule" do
    assert :ok = Oban.Testing.perform_job(ControlPlane.Jobs.NoteStalled, %{}, repo: Repo)
    assert :ok = Oban.Testing.perform_job(ControlPlane.Jobs.NoteStalled, %{}, repo: Repo)

    assert Enum.any?(
             ControlPlane.Schedule.crontab(false),
             &match?({_, ControlPlane.Jobs.NoteStalled}, &1)
           )
  end
end
