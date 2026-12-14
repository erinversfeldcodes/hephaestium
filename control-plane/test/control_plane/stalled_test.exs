defmodule ControlPlane.StalledTest do
  @moduledoc """
  A ticket that is running with nothing claimed and nothing happening is shown as stalled, with
  what it waits for and since when; a worker that refuses claims for want of disk is shown
  refusing with its figures, and a ticket whose every worker refuses says so. Times are seeded
  relative to now, so no test depends on the date or the hour.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Test
  import Plug.Conn
  import Ecto.Query, only: [from: 2]

  alias ControlPlane.Api.{Router, Session, Settings, UsedStates}
  alias ControlPlane.Api.Read
  alias ControlPlane.{DeviceToken, DeviceTokens, Fixtures, Repo, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @gb 1_000_000_000

  setup do
    start_supervised!(UsedStates)
    saved = Application.fetch_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, repositories: [@repo])
    link = Application.fetch_env(:control_plane, :executor_link)
    Application.put_env(:control_plane, :executor_link, enabled: true)

    on_exit(fn ->
      Application.delete_env(:control_plane, :stalled)

      case link do
        {:ok, value} -> Application.put_env(:control_plane, :executor_link, value)
        :error -> Application.delete_env(:control_plane, :executor_link)
      end

      case saved do
        {:ok, value} -> Application.put_env(:control_plane, :intake, value)
        :error -> Application.delete_env(:control_plane, :intake)
      end
    end)

    :ok
  end

  defp ago(minutes), do: DateTime.add(DateTime.utc_now(), -minutes * 60, :second)

  # A ticket's workload, made `minutes` ago in `state`, approved by `approver`.
  defp seed(number, state, minutes, approver \\ "octocat", extra \\ []) do
    id = Ecto.UUID.generate()

    {:ok, _} =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Map.put("approval", %{"approvedBy" => approver})
      |> Workloads.create()

    {1, _} =
      Repo.update_all(
        from(w in Workload, where: w.id == ^id),
        set: [state: state, inserted_at: ago(minutes), updated_at: DateTime.utc_now()] ++ extra
      )

    id
  end

  # A worker of `login` that was in touch a few seconds ago.
  defp worker(login, name \\ "laptop") do
    {:ok, %{record: record}} = DeviceTokens.issue(login, name)

    Repo.update_all(from(t in DeviceToken, where: t.id == ^record.id),
      set: [last_seen_at: DateTime.add(DateTime.utc_now(), -10, :second)]
    )

    Repo.get!(DeviceToken, record.id)
  end

  defp event_at(id, sequence, minutes) do
    {:ok, _} =
      ControlPlane.Events.append(
        id,
        Fixtures.event(id, sequence, Fixtures.started(), ago(minutes))
      )
  end

  defp stalled(number) do
    row = Enum.find(Read.Tickets.tickets(50, 0), &(&1.number == number))
    row.stalled
  end

  defp pull(number, state, checks, minutes) do
    Repo.query!(
      """
      INSERT INTO pull_requests (repository, number, url, state, checks, head_sha, changed_at, refreshed_at)
      VALUES ($1, $2, $3, $4, $5, 'abc', $6, $6)
      """,
      [@repo, number, "https://github.com/#{@repo}/pull/#{number}", state, checks, ago(minutes)]
    )

    id = Repo.one(from w in Workload, where: w.ticket_number == ^number, select: w.id, limit: 1)

    Workloads.keep_record(id, %{
      "outcome" => "OUTCOME_COMPLETED",
      "pullRequest" => %{"url" => "https://github.com/#{@repo}/pull/#{number}"}
    })
  end

  defp listed do
    settings =
      Settings.build!(
        secret_key_base: String.duplicate("k", 64),
        client_id: "id",
        client_secret: "secret",
        base_url: "https://heph.test",
        allowed_logins: ["octocat"],
        github: ControlPlane.StandInGitHubLogin,
        session_ttl: 3600,
        poll_ms: 20
      )

    conn(:get, "/api/device-tokens")
    |> put_req_header("cookie", "heph_session=" <> Session.token("octocat", settings))
    |> Router.call(Router.init(settings: settings))
    |> Map.fetch!(:resp_body)
    |> Jason.decode!()
  end

  describe "a ticket that is running" do
    test "with a workload claimed and recent events is not stalled" do
      id = seed(1, "running", 180, "octocat", claimed_at: ago(170))
      event_at(id, 1, 2)
      worker("octocat")

      assert stalled(1) == nil
    end

    test "with nothing claimed for longer than the time is stalled, waiting for a worker, since it was queued" do
      seed(2, "queued", 120)
      worker("octocat")

      assert %{waiting_for: "worker", since: since, text: text} = stalled(2)
      assert_in_delta DateTime.diff(DateTime.utc_now(), since), 120 * 60, 5
      assert text =~ "worker to claim it"
    end

    test "with nothing claimed for less than the time is not stalled" do
      seed(3, "queued", 10)
      worker("octocat")

      assert stalled(3) == nil
    end

    test "with an event lately is not stalled however long ago it was queued" do
      earlier = seed(4, "completed", 300)
      event_at(earlier, 1, 5)
      seed(4, "queued", 120)
      worker("octocat")

      assert stalled(4) == nil
    end

    test "is stalled from its last event, not from when it was queued" do
      earlier = seed(5, "completed", 600)
      event_at(earlier, 1, 90)
      seed(5, "queued", 200)
      worker("octocat")

      assert %{since: since} = stalled(5)
      assert_in_delta DateTime.diff(DateTime.utc_now(), since), 90 * 60, 5
    end

    test "waiting for a worker whose login does not match says no worker is there for its approver" do
      seed(6, "queued", 120, "octocat")
      worker("someone-else")

      assert %{waiting_for: "no_worker", text: text} = stalled(6)
      assert text =~ "no worker is connected for octocat"
    end

    test "waiting for a worker that has not been in touch lately says so too" do
      seed(7, "queued", 120, "octocat")
      record = worker("octocat")

      Repo.update_all(from(t in DeviceToken, where: t.id == ^record.id),
        set: [last_seen_at: ago(600)]
      )

      assert %{waiting_for: "no_worker"} = stalled(7)
    end

    test "waiting on a blocker says what holds it" do
      seed(8, "queued", 120)
      seed(9, "running", 200, "octocat", claimed_at: ago(190))
      worker("octocat")
      Repo.insert!(%ControlPlane.TicketBlock{repository: @repo, blocked: 8, blocker: 9})

      assert %{waiting_for: "held", text: text} = stalled(8)
      row = Enum.find(Read.Tickets.tickets(50, 0), &(&1.number == 8))
      assert text == row.held
    end

    test "with its change pushed and its checks pending for too long is waiting for a check" do
      seed(10, "completed", 180)
      worker("octocat")
      pull(10, "open", "pending", 180)

      assert %{waiting_for: "check", text: text} = stalled(10)
      assert text =~ "check"
    end

    test "with its checks passing is not stalled: it is ready to merge" do
      seed(11, "completed", 180)
      pull(11, "open", "passing", 180)

      assert stalled(11) == nil
    end

    test "that a person must answer is not stalled: it needs them" do
      seed(12, "failed", 180)
      assert stalled(12) == nil
    end

    test "a ticket page carries the same finding" do
      seed(13, "queued", 120)
      worker("octocat")

      assert %{stalled: %{waiting_for: "worker"}} = Read.Tickets.ticket(@repo, 13)
    end
  end

  describe "a worker refusing for want of disk" do
    test "is shown refusing with its free bytes and its floor, and one above its floor is not" do
      refusing = worker("octocat", "small")
      roomy = worker("octocat", "big")
      DeviceTokens.disk(refusing, true, 4 * @gb, 5 * @gb)
      DeviceTokens.disk(roomy, false, 90 * @gb, 5 * @gb)

      %{"tokens" => tokens} = listed()

      assert %{
               "disk" => %{
                 "refusing" => true,
                 "freeBytes" => 4_000_000_000,
                 "floorBytes" => 5_000_000_000,
                 "refusingSince" => since
               }
             } = Enum.find(tokens, &(&1["name"] == "small"))

      assert is_binary(since)

      assert %{"disk" => %{"refusing" => false, "freeBytes" => 90_000_000_000}} =
               Enum.find(tokens, &(&1["name"] == "big"))
    end

    test "that has said nothing of its disk has no disk to show" do
      worker("octocat", "quiet")
      assert %{"disk" => nil} = Enum.find(listed()["tokens"], &(&1["name"] == "quiet"))
    end

    test "clears on its own, and the clearing is shown the same way" do
      record = worker("octocat", "laptop")
      DeviceTokens.disk(record, true, 4 * @gb, 5 * @gb)
      DeviceTokens.disk(record, false, 9 * @gb, 5 * @gb)

      assert %{"disk" => %{"refusing" => false, "refusingSince" => since, "clearedAt" => cleared}} =
               Enum.find(listed()["tokens"], &(&1["name"] == "laptop"))

      assert is_binary(since) and is_binary(cleared)
    end

    test "that refuses again after clearing is refusing again, with no clearing shown" do
      record = worker("octocat", "laptop")
      DeviceTokens.disk(record, true, 4 * @gb, 5 * @gb)
      DeviceTokens.disk(record, false, 9 * @gb, 5 * @gb)
      DeviceTokens.disk(record, true, 3 * @gb, 5 * @gb)

      assert %{"disk" => %{"refusing" => true, "clearedAt" => nil}} =
               Enum.find(listed()["tokens"], &(&1["name"] == "laptop"))
    end

    test "is what a ticket waits for when its only worker is refusing" do
      seed(20, "queued", 120)
      record = worker("octocat")
      DeviceTokens.disk(record, true, 4_100_000_000, 5 * @gb)

      assert %{waiting_for: "disk", text: text} = stalled(20)
      assert text =~ "no worker is claiming: free disk is 4.1 GB, the floor is 5 GB"
    end

    test "is not what a ticket waits for when another worker of its approver is claiming" do
      seed(21, "queued", 120)
      DeviceTokens.disk(worker("octocat", "small"), true, 4 * @gb, 5 * @gb)
      worker("octocat", "big")

      assert %{waiting_for: "worker"} = stalled(21)
    end

    test "a refusing worker of someone else is not what a ticket of this approver waits for" do
      seed(22, "queued", 120, "octocat")
      DeviceTokens.disk(worker("someone-else"), true, 4 * @gb, 5 * @gb)

      assert %{waiting_for: "no_worker"} = stalled(22)
    end

    test "a refusal that has cleared is not what a ticket waits for" do
      seed(23, "queued", 120)
      record = worker("octocat")
      DeviceTokens.disk(record, true, 4 * @gb, 5 * @gb)
      DeviceTokens.disk(record, false, 9 * @gb, 5 * @gb)

      assert %{waiting_for: "worker"} = stalled(23)
    end
  end

  describe "the setting" do
    test "a ticket that has waited less than the configured time is not stalled, and more is" do
      seed(30, "queued", 30)
      worker("octocat")
      assert stalled(30) == nil

      Application.put_env(:control_plane, :stalled, after_minutes: 10)

      assert %{waiting_for: "worker"} = stalled(30)
    end

    test "is an hour unless it is set" do
      assert ControlPlane.Stalled.after_minutes() == 60
    end
  end
end
