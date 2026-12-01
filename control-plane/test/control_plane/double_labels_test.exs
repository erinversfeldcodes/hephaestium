defmodule ControlPlane.DoubleLabelsTest do
  @moduledoc """
  A ticket already carrying two state labels is corrected to the one its newest run and the
  settling of its pull request say, even when the run is long settled or the ticket closed.
  GitHub is the stand-in `gh`; that GitHub lists issues having both of two labels is its own
  documented behaviour and is not proved here.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{DoubleLabels, Events, SettleAnnouncement, StandInGitHub, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issue "repos/#{@repo}/issues/12"
  @pr_url "https://github.com/#{@repo}/pull/52"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-double-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)

    Application.put_env(:control_plane, :intake,
      gh: gh.gh,
      heph: gh.heph,
      repositories: [@repo]
    )

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
    end)

    for [a, b] <- DoubleLabels.pairs(), do: StandInGitHub.respond(gh, list(a, b), [])

    %{gh: gh}
  end

  defp list(a, b, page \\ 1),
    do: "repos/#{@repo}/issues?labels=#{a},#{b}&state=all&per_page=10&page=#{page}"

  # The ticket shows up as having both of these, with these labels in all.
  defp carries(gh, labels, state \\ "closed") do
    [a, b] = Enum.find(DoubleLabels.pairs(), fn pair -> Enum.all?(pair, &(&1 in labels)) end)

    StandInGitHub.respond(gh, list(a, b), [
      %{"number" => 12, "state" => state, "labels" => Enum.map(labels, &%{"name" => &1})}
    ])
  end

  defp ran(outcome, record \\ %{}) do
    {:ok, run} =
      workload() |> put_in(["ticket", "number"], "12") |> Workloads.create()

    {:ok, _} = Events.append(run.id, event(run.id, 1, started()))
    {:ok, _} = Events.append(run.id, event(run.id, 2, finished(outcome, "")))
    Workloads.keep_record(run.id, record)
    run
  end

  defp settled_as(announced) do
    run = ran("OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
    true = SettleAnnouncement.claim(@repo, 52, "abc", announced)
    Workloads.settle(run.id)
  end

  defp removed(gh),
    do: for({"DELETE", @issue <> "/labels/" <> label, _} <- StandInGitHub.writes(gh), do: label)

  defp added(gh),
    do: for({"POST", @issue <> "/labels", [field]} <- StandInGitHub.writes(gh), do: field)

  test "a closed ticket settled done loses the failed label left over", %{gh: gh} do
    settled_as("done")
    carries(gh, ["heph:failed", "heph:done", "heph:ready"])

    DoubleLabels.correct([@repo])

    assert removed(gh) == ["heph%3Afailed"]
    assert added(gh) == [], "it has the right one already"
  end

  test "a failed run's ticket keeps failed", %{gh: gh} do
    ran("OUTCOME_FAILED")
    carries(gh, ["heph:running", "heph:failed"], "open")

    DoubleLabels.correct([@repo])

    assert removed(gh) == ["heph%3Arunning"]
  end

  test "the right label is added where neither of the two is it", %{gh: gh} do
    ran("OUTCOME_BLOCKED")
    carries(gh, ["heph:running", "heph:done"])

    DoubleLabels.correct([@repo])

    assert Enum.sort(removed(gh)) == ["heph%3Adone", "heph%3Arunning"]
    assert added(gh) == ["labels[]=heph:blocked"]
  end

  test "a ticket nothing is known of is left as it is", %{gh: gh} do
    carries(gh, ["heph:failed", "heph:done"])

    DoubleLabels.correct([@repo])

    assert StandInGitHub.writes(gh) == []
  end

  test "a completed run whose settling is not known is left, not guessed", %{gh: gh} do
    run = ran("OUTCOME_COMPLETED", %{"pullRequest" => %{"url" => @pr_url}})
    Workloads.settle(run.id)
    carries(gh, ["heph:failed", "heph:done"])

    DoubleLabels.correct([@repo])

    assert StandInGitHub.writes(gh) == []
  end

  # A page full of tickets nothing is known of must not hide the ones behind it.
  test "each pass reads the next page of a full list, and starts again after the last",
       %{gh: gh} do
    settled_as("done")
    [a, b] = ["heph:done", "heph:failed"]
    pair = Enum.find(DoubleLabels.pairs(), &(a in &1 and b in &1))
    [first, second] = pair
    labels = Enum.map(pair, &%{"name" => &1})

    full = for n <- 100..109, do: %{"number" => n, "state" => "closed", "labels" => labels}
    StandInGitHub.respond(gh, list(first, second), full)

    StandInGitHub.respond(gh, list(first, second, 2), [
      %{"number" => 12, "state" => "closed", "labels" => labels}
    ])

    DoubleLabels.correct([@repo])
    assert removed(gh) == [], "the first page holds nothing that can be corrected"

    DoubleLabels.correct([@repo])
    assert removed(gh) == ["heph%3Afailed"]

    DoubleLabels.correct([@repo])

    asked = gh.dir |> Path.join("gh-calls.log") |> File.read!()
    pages = Regex.scan(~r/labels=#{first},#{second}&state=all&per_page=10&page=(\d)/, asked)
    assert Enum.map(pages, &List.last/1) == ["1", "2", "1"]
  end

  test "each pass asks once for each pair of labels", %{gh: gh} do
    DoubleLabels.correct([@repo])

    asked =
      gh.dir |> Path.join("gh-calls.log") |> File.read!() |> String.split("\n", trim: true)

    assert Enum.count(asked, &(&1 =~ "state=all")) == 6
  end
end
