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
  defp failed(number, diagnosis \\ @diagnosis) do
    document = put_in(workload(), ["ticket", "number"], Integer.to_string(number))
    document = Map.put(document, "id", Ecto.UUID.generate())
    {:ok, run} = Workloads.create(document)
    {:ok, _} = Events.append(run.id, event(run.id, 1, started()))
    {:ok, _} = Events.append(run.id, event(run.id, 2, finished("OUTCOME_FAILED", "it stopped")))

    Workloads.keep_record(run.id, %{
      "outcome" => "OUTCOME_FAILED",
      "diagnosis" => diagnosis,
      "timeSpent" => %{"byKind" => [%{"kind" => "tests", "ms" => "1200000"}]}
    })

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
end
