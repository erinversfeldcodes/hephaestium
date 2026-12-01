defmodule ControlPlane.DiagnosesTest do
  @moduledoc """
  A failed run's diagnosis is asked for, shown on the ticket, given to the next attempt, and,
  when the same cause in the system that runs the work stops several tickets, raised once as a
  proposed ticket. GitHub is the stand-in `gh`.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{Diagnoses, EarlierAttempts, Events, StandInGitHub, Tickets, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issues "repos/#{@repo}/issues"
  @diagnosis %{
    "cause" => "tests-too-slow",
    "said" => "The whole suite was run and did not finish.",
    "harness" => true
  }

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-diagnoses-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    before = Application.get_env(:control_plane, :diagnose)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])
    Application.put_env(:control_plane, :diagnose, true)

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.put_env(:control_plane, :diagnose, before)
      File.rm_rf(dir)
    end)

    StandInGitHub.respond_write(gh, "POST", @issues, %{"number" => 99, "id" => 9900})
    %{gh: gh}
  end

  # A failed run of this ticket, diagnosed so.
  @spent %{"byKind" => [%{"kind" => "tests", "ms" => "1200000"}]}

  defp failed(number, diagnosis \\ @diagnosis, spent \\ @spent) do
    document = put_in(workload(), ["ticket", "number"], Integer.to_string(number))
    document = Map.put(document, "id", Ecto.UUID.generate())
    {:ok, run} = Workloads.create(document)
    {:ok, _} = Events.append(run.id, event(run.id, 1, started()))
    {:ok, _} = Events.append(run.id, event(run.id, 2, finished("OUTCOME_FAILED", "it stopped")))

    record = %{"outcome" => "OUTCOME_FAILED", "timeSpent" => spent}
    record = if diagnosis, do: Map.put(record, "diagnosis", diagnosis), else: record
    Workloads.keep_record(run.id, record)

    Workloads.get(run.id)
  end

  defp writes(gh, endpoint),
    do: for({"POST", ^endpoint, fields} <- StandInGitHub.writes(gh), do: fields)

  defp raised(gh), do: writes(gh, @issues)

  test "a run is asked for a diagnosis and told the causes already known" do
    failed(1)

    asked = Diagnoses.ask(%{"id" => "x"})

    assert asked["diagnose"] == true
    assert asked["knownCauses"] == ["tests-too-slow"]

    Application.put_env(:control_plane, :diagnose, false)
    assert Diagnoses.ask(%{"id" => "x"}) == %{"id" => "x"}
  end

  test "the failure comment says what stopped the run", %{gh: gh} do
    Tickets.ended(failed(1))

    assert [["body=" <> body]] = writes(gh, @issues <> "/1/comments")
    assert body =~ "What stopped it"
    assert body =~ "The whole suite was run and did not finish."
  end

  test "the next attempt is told the diagnosis and where the time went" do
    failed(1)

    assert %{"earlierAttempts" => [%{"why" => why}]} = EarlierAttempts.add(%{}, @repo, 1)
    assert why =~ "The whole suite was run and did not finish."
    assert why =~ "tests 20 min"
  end

  # The summary is given whole: the longest calls say what to avoid, and one that never
  # returned is often what stopped the run.
  test "the next attempt is told the longest calls and the ones that never returned" do
    failed(1, nil, %{
      "byKind" => [%{"kind" => "tests", "ms" => "1200000"}],
      "longest" => [
        %{
          "name" => "Bash",
          "command" => "mix test " <> String.duplicate("x", 900),
          "ms" => "600000"
        }
      ],
      "unreturned" => [%{"name" => "Bash", "command" => "npm run test:browser", "ms" => "540000"}]
    })

    assert %{"earlierAttempts" => [%{"why" => why}]} = EarlierAttempts.add(%{}, @repo, 1)
    assert why =~ "longest: 10 min, mix test"
    assert why =~ "never returned: 9 min, npm run test:browser"
    # A command is cut, so that one of them cannot push out why the run ended.
    refute why =~ String.duplicate("x", 300)
  end

  test "the same cause on three tickets is raised once, as a ticket nobody has approved",
       %{gh: gh} do
    Tickets.ended(failed(1))
    Tickets.ended(failed(2))
    assert raised(gh) == []

    Tickets.ended(failed(3))
    Tickets.ended(failed(4))

    assert [["title=" <> title, "body=" <> body]] = raised(gh)
    assert title =~ "tests-too-slow"
    for number <- 1..3, do: assert(body =~ "##{number}")

    refute Enum.any?(StandInGitHub.writes(gh), fn {_, endpoint, _} -> endpoint =~ "/99/labels" end)
  end

  test "one ticket failing three times is one ticket, not three", %{gh: gh} do
    for _ <- 1..3, do: Tickets.ended(failed(1))

    assert raised(gh) == []
  end

  test "a cause in the ticket or its code is not raised against the system", %{gh: gh} do
    for number <- 1..3,
        do: Tickets.ended(failed(number, Map.put(@diagnosis, "harness", false)))

    assert raised(gh) == []
  end

  test "a cause that could not be raised is raised by the next run that has it", %{gh: gh} do
    StandInGitHub.fail_write(gh, "POST", @issues, "gh: HTTP 502")
    for number <- 1..3, do: Tickets.ended(failed(number))
    assert Repo.aggregate("raised_causes", :count) == 0, "nothing was raised"

    StandInGitHub.clear_write_failure(gh, "POST", @issues)
    Tickets.ended(failed(4))

    assert Repo.aggregate("raised_causes", :count) == 1
  end

  test "with a dashboard address the agent's words are not on a public ticket", %{gh: gh} do
    previous = Application.get_env(:control_plane, :dashboard)
    on_exit(fn -> Application.put_env(:control_plane, :dashboard, previous || []) end)
    Application.put_env(:control_plane, :dashboard, url: "https://heph.example")

    for number <- 1..3, do: Tickets.ended(failed(number))

    refute Enum.any?(StandInGitHub.writes(gh), fn {_, _, fields} ->
             Enum.any?(fields, &(is_binary(&1) and &1 =~ "did not finish"))
           end)

    assert [_] = raised(gh)
  end

  # A revision and a copy carry the request of the run before them, with what it asked.
  # The names the executor reads, from the case its own tests accept.
  test "a request asks for a diagnosis by the fields of the contract" do
    wanted =
      "../../../cases/runtime/Workload/valid/revision-for-review-findings.json"
      |> Path.expand(__DIR__)
      |> File.read!()
      |> Jason.decode!()
      |> Map.take(["diagnose", "knownCauses"])

    failed(1)

    assert Diagnoses.ask(%{}) == wanted
  end

  test "turning diagnoses off takes the ask out of a request made from an earlier one" do
    earlier = %{"id" => "x", "diagnose" => true, "knownCauses" => ["old-cause"]}

    Application.put_env(:control_plane, :diagnose, false)
    assert Diagnoses.ask(earlier) == %{"id" => "x"}

    Application.put_env(:control_plane, :diagnose, true)
    assert Diagnoses.ask(earlier) == %{"id" => "x", "diagnose" => true}
  end

  # The proposal may be filed in a repository that is public while the stopped runs are not.
  test "a proposal filed elsewhere names no other repository, ticket or account", %{gh: gh} do
    Application.put_env(:control_plane, :harness_repository, "acme/harness")
    on_exit(fn -> Application.delete_env(:control_plane, :harness_repository) end)

    StandInGitHub.respond_write(gh, "POST", "repos/acme/harness/issues", %{
      "number" => 5,
      "id" => 1
    })

    for number <- 1..3, do: Tickets.ended(failed(number))

    assert [["title=" <> _, "body=" <> body]] = writes(gh, "repos/acme/harness/issues")
    refute body =~ @repo
    refute body =~ "gazebolang"
    refute body =~ "#1"
    refute body =~ @diagnosis["said"]
    assert body =~ "3 tickets"
  end

  test "a cause that is not a short name proposes nothing and stops nothing", %{gh: gh} do
    for cause <- [String.duplicate("a", 300), "Not A Name", "x\ny"] do
      for number <- 1..3 do
        run = failed(number, Map.put(@diagnosis, "cause", cause))
        assert :ok = Tickets.ended(run)
      end
    end

    assert raised(gh) == []
  end
end
