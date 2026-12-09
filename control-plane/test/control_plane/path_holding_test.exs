defmodule ControlPlane.PathHoldingTest do
  @moduledoc """
  A ticket that names the paths it may change is not started while another ticket of the same
  repository that is running names paths that could be the same files: it waits, and says which
  ticket holds the path and which pattern collides. A ticket that names none is never held back and
  holds nothing back, and two that name paths proved apart run together.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{DeviceTokens, Leases, Repo, Scheduling, Workload, Workloads}

  setup do
    {:ok, %{record: token}} = DeviceTokens.issue("erinversfeldcodes", "laptop")
    DeviceTokens.slots(token, 8)
    DeviceTokens.seen(token)
    %{token: Repo.get!(ControlPlane.DeviceToken, token.id)}
  end

  # A queued run of a ticket, which names these paths or none.
  defp queue(number, paths, edit \\ & &1) do
    document =
      workload()
      |> put_in(["approval", "approvedBy"], "erinversfeldcodes")
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> then(fn document ->
        if paths == [], do: document, else: put_in(document, ["ticket", "changePaths"], paths)
      end)
      |> edit.()

    {:ok, record} = Workloads.create(document)
    record.id
  end

  defp claimed(token) do
    case Leases.claim(token) do
      {:ok, workload} -> workload.id
      :none -> nil
    end
  end

  defp finish(id, state \\ "completed"),
    do: Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: state])

  describe "two tickets whose paths could be the same files" do
    test "never run at once: the second waits until the first ends", %{token: token} do
      first = queue(1, ["src/auth/**"])
      second = queue(2, ["src/a*"])

      assert claimed(token) == first
      assert claimed(token) == nil
      assert Workloads.get(second).state == "queued"

      finish(first)
      assert claimed(token) == second
    end

    test "say which ticket holds the path and which pattern collides", %{token: token} do
      first = queue(1, ["docs/**", "src/auth/**"])
      second = queue(2, ["lib/**", "src/a*"])
      assert claimed(token) == first

      held = Scheduling.held(Workloads.get(second))

      assert held =~ "waits for #1"
      assert held =~ "may change src/auth/**"
      assert held =~ "this ticket may change src/a*"
    end

    test "are held by the local runner's claim as a worker's", %{token: token} do
      first = queue(1, ["src/**"])
      second = queue(2, ["src/auth/x.rs"])

      assert {:ok, %Workload{id: ^first}} = Workloads.claim(first)
      assert Workloads.claim(second) == :held
      assert Workloads.get(second).state == "queued"

      finish(first)
      assert {:ok, %Workload{id: ^second}} = Workloads.claim(second)
      _ = token
    end

    test "hold each other only once one is running: a ticket that only waits holds nothing" do
      first = queue(1, ["src/**"])
      second = queue(2, ["src/auth/**"])

      assert Scheduling.held(Workloads.get(second)) == nil
      assert {:ok, %Workload{id: ^first}} = Workloads.claim(first)
      assert Scheduling.held(Workloads.get(second)) =~ "#1"
    end

    test "run at once when one is in another repository", %{token: token} do
      first = queue(1, ["src/**"])
      other = queue(2, ["src/**"], &put_in(&1, ["repository", "name"], "elsewhere"))

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort([first, other])
    end

    test "a ticket's own revision is not held by its own run", %{token: token} do
      first = queue(1, ["src/**"])
      assert claimed(token) == first
      finish(first)

      revision =
        queue(1, ["src/**"], &Map.put(&1, "revision", %{"pullRequestNumber" => "1"}))

      assert claimed(token) == revision
    end
  end

  describe "two tickets whose paths are proved apart" do
    test "run at once", %{token: token} do
      first = queue(1, ["src/auth/**"])
      second = queue(2, ["src/authz/**"])

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort([first, second])
      assert Scheduling.held(Workloads.get(second)) == nil
    end

    test "run at once with different case on a part that differs in more than case", %{
      token: token
    } do
      first = queue(1, ["DOCS/**"])
      second = queue(2, ["src/**"])

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort([first, second])
    end
  end

  describe "a ticket that names no paths" do
    test "is not held back by a running ticket that names some", %{token: token} do
      first = queue(1, ["**"])
      free = queue(2, [])

      assert claimed(token) == first
      assert claimed(token) == free
      assert Scheduling.held(Workloads.get(free)) == nil
    end

    test "holds nothing back: a ticket that names paths is not held by it", %{token: token} do
      free = queue(1, [])
      listed = queue(2, ["**"])

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort([free, listed])
    end

    test "a ticket whose list could not be read names none and holds nothing back",
         %{token: token} do
      broken =
        queue(1, [], &put_in(&1, ["ticket", "changePathsProblem"], "it is empty"))

      listed = queue(2, ["**"])

      assert Enum.sort([claimed(token), claimed(token)]) == Enum.sort([broken, listed])
    end
  end

  describe "work that changes nothing" do
    test "a review of a listed ticket neither is held nor holds a path", %{token: token} do
      first = queue(1, ["src/**"])
      assert claimed(token) == first

      review =
        queue(
          2,
          ["src/**"],
          &Map.put(&1, "review", %{"pullRequestNumber" => "1", "lens" => "spec"})
        )

      assert claimed(token) == review

      # And the review, running, holds nothing against a ticket whose own listed run has ended.
      finish(first)
      third = queue(3, ["src/auth/**"])
      assert claimed(token) == third
    end
  end

  describe "a push refused for a file outside the paths" do
    # What the executor writes for it: a run that ended blocked with its question, and the refusal
    # on its record under the output layer.
    setup do
      id = queue(1, ["web/**"])
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: "blocked"])

      :ok =
        Workloads.keep_record(id, %{
          "outcome" => "OUTCOME_BLOCKED",
          "question" =>
            "The change touches `docs/outside.txt` outside the paths this ticket may change (`web/**`), so nothing was pushed. Either widen the list under \"Paths it may change\" in the ticket to cover them and approve the ticket again, or answer that you want a smaller change that stays inside the list.",
          "refused" => [
            %{
              "layer" => "output",
              "what" => "push of the change",
              "why" =>
                "nothing was pushed: the change touches `docs/outside.txt` outside the paths the ticket may change"
            }
          ]
        })

      %{id: id}
    end

    test "reaches the ticket as a person's question that names the file", %{id: id} do
      page = ControlPlane.Api.Read.Tickets.ticket("erinversfeldcodes/gazebolang", 1)

      assert %{kind: "question", text: text} = page.needs
      assert text =~ "docs/outside.txt"
      assert text =~ "widen the list"
      assert text =~ "smaller change"
      assert [%{workload: ^id}] = ControlPlane.Api.Read.Questions.questions()
    end

    test "is on the run's page and counted against the output layer", %{id: id} do
      run = ControlPlane.Api.Read.Workload.workload(Workloads.get(id))

      assert [%{layer: "output", why: why}] = run.refused
      assert why =~ "docs/outside.txt"

      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [finished_at: DateTime.utc_now()]
      )

      today = ControlPlane.Refusals.per_day(DateTime.utc_now(), 1)
      assert today.total == 1
      assert [%{by_layer: %{"output" => 1}}] = today.days
    end
  end

  describe "what a ticket page and the board show" do
    test "the board's row says what holds a ticket that waits", %{token: token} do
      previous = Application.get_env(:control_plane, :intake)

      Application.put_env(:control_plane, :intake, repositories: ["erinversfeldcodes/gazebolang"])

      on_exit(fn -> Application.put_env(:control_plane, :intake, previous) end)

      first = queue(1, ["src/auth/**"])
      queue(2, ["src/a*"])
      assert claimed(token) == first

      rows = ControlPlane.Api.Read.Tickets.tickets(10, 0)

      assert Enum.find(rows, &(&1.number == 2)).held =~ "waits for #1"
      assert Enum.find(rows, &(&1.number == 1)).held == nil
    end

    test "the ticket's page carries its list and what holds it", %{token: token} do
      first = queue(1, ["src/auth/**"])
      queue(2, ["lib/**", "src/a*"])
      assert claimed(token) == first

      page = ControlPlane.Api.Read.Tickets.ticket("erinversfeldcodes/gazebolang", 2)

      assert page.paths == ["lib/**", "src/a*"]
      assert page.held =~ "waits for #1"
      assert page.held =~ "may change src/auth/**"

      holder = ControlPlane.Api.Read.Tickets.ticket("erinversfeldcodes/gazebolang", 1)
      assert holder.paths == ["src/auth/**"]
      assert holder.held == nil
    end

    test "a ticket page of a ticket that names no list says so with an empty list" do
      queue(3, [])

      page = ControlPlane.Api.Read.Tickets.ticket("erinversfeldcodes/gazebolang", 3)

      assert page.paths == []
      assert page.held == nil
    end
  end
end
