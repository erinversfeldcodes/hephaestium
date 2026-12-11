defmodule ControlPlane.FollowUpsTest do
  @moduledoc """
  The tickets an agent proposes are filed by the control plane with its own credential: each as
  an issue with no label at all, never one that starts work, once for each title on a ticket, at
  most five a run, and named on the ticket. GitHub is the stand-in `gh`, so these show the writes
  the control plane makes, not that GitHub accepts them.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{Api.Read, Events, FollowUps, StandInGitHub, Tickets, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @issues "repos/#{@repo}/issues"
  @ticket "#{@issues}/12"

  setup do
    gh = StandInGitHub.install_for_test("follow-ups")

    for n <- 1..8,
        do:
          StandInGitHub.respond_write(
            gh,
            "POST",
            @issues,
            %{"number" => 500 + n, "id" => 5000 + n},
            n
          )

    %{gh: gh}
  end

  defp entry(title, extra \\ %{}),
    do: Map.merge(%{"title" => title, "reproduce" => "Run it and see #{title}."}, extra)

  # A run of ticket 12 that ended, with the record the executor would have kept.
  defp ended(record, outcome \\ "OUTCOME_COMPLETED", revision? \\ false) do
    document = Map.put(workload(), "id", Ecto.UUID.generate())

    document =
      if revision? do
        Map.put(document, "revision", %{
          "attempt" => 1,
          "pullRequestNumber" => "52",
          "pullRequestUrl" => "https://github.com/#{@repo}/pull/52"
        })
      else
        document
      end

    {:ok, run} = Workloads.create(document)
    {:ok, _} = Events.append(run.id, event(run.id, 1, started()))
    {:ok, _} = Events.append(run.id, event(run.id, 2, finished(outcome, "done")))
    Workloads.keep_record(run.id, Map.put(record, "outcome", outcome))
    run = Workloads.get(run.id)
    :ok = Tickets.ended(run)
    run
  end

  defp created(gh), do: for({"POST", @issues, fields} <- StandInGitHub.writes(gh), do: fields)

  defp labelled(gh),
    do:
      for(
        {_, endpoint, fields} <- StandInGitHub.writes(gh),
        String.contains?(endpoint, "/labels") or
          Enum.any?(fields, &String.starts_with?(&1, "labels")),
        # The run's own ticket gets its state labels; a proposed one (500 and above) never does.
        not String.starts_with?(endpoint, @ticket),
        do: {endpoint, fields}
      )

  defp comments(gh), do: StandInGitHub.comment_bodies(gh, @ticket <> "/comments")

  test "an entry becomes an issue with no label, marked as proposed by the run of its ticket", %{
    gh: gh
  } do
    ended(%{
      "followUps" => [
        entry("The retry loop spins on an empty token", %{
          "cause" => "The length is checked late.",
          "proposedFix" => "Check before the loop."
        })
      ]
    })

    assert [["title=The retry loop spins on an empty token", "body=" <> body]] = created(gh)
    assert body =~ "Proposed by the run of ticket #12"
    assert body =~ "https://github.com/#{@repo}/issues/12"
    assert body =~ "Run it and see The retry loop spins on an empty token."
    assert body =~ "The length is checked late."
    assert body =~ "Check before the loop."
    assert body =~ "nothing runs it until a person approves it"
    assert body =~ "first draft", "the issue says it is a draft for a person to review"

    assert body =~ "Edit it as needed before you approve it",
           "and that it is to be edited before it is approved"

    assert labelled(gh) == [], "no label is written to a proposed issue"
    assert [text] = Enum.filter(comments(gh), &(&1 =~ "follow-up"))
    assert text =~ "#501"
  end

  test "an entry that asks for heph:ready is created without it, and the ticket says so", %{
    gh: gh
  } do
    ended(%{
      "followUps" => [
        entry("Planted", %{"requestedLabels" => ["heph:ready", "heph:done", "bug"]})
      ]
    })

    assert [["title=Planted", "body=" <> body]] = created(gh)
    refute body =~ "heph:ready"
    assert labelled(gh) == []
    assert [text] = Enum.filter(comments(gh), &(&1 =~ "follow-up"))
    assert text =~ "asked for the label"
    assert text =~ "`heph:ready`"
    assert text =~ "without"
  end

  test "a title already proposed from the same ticket is not filed again", %{gh: gh} do
    ended(%{"followUps" => [entry("Same gap")]})

    ended(
      %{"followUps" => [entry("  same   GAP "), entry("Another gap")]},
      "OUTCOME_COMPLETED",
      true
    )

    assert [["title=Same gap" | _], ["title=Another gap" | _]] = created(gh)
    assert Enum.any?(comments(gh), &(&1 =~ "already proposed"))
  end

  test "the same run ending twice files nothing the second time", %{gh: gh} do
    run = ended(%{"followUps" => [entry("Once")]})

    :ok = Tickets.ended(run)

    assert length(created(gh)) == 1
  end

  test "six entries file five", %{gh: gh} do
    ended(%{"followUps" => for(n <- 1..6, do: entry("Gap number #{n}"))})

    assert length(created(gh)) == 5
    assert Enum.any?(comments(gh), &(&1 =~ "at most 5"))
  end

  test "a record whose list cannot be used files nothing and says what the executor noted", %{
    gh: gh
  } do
    ended(%{
      "followUps" => "not a list",
      "followUpsNote" => "the follow-up file was ignored: the file is not valid JSON"
    })

    ended(%{"followUps" => [%{"title" => ""}, %{"reproduce" => "r"}, 7, nil]})

    assert created(gh) == []
    assert Enum.any?(comments(gh), &(&1 =~ "the file is not valid JSON"))
  end

  test "a run that failed proposes nothing", %{gh: gh} do
    ended(%{"followUps" => [entry("From a failed run")]}, "OUTCOME_FAILED")

    assert created(gh) == []
  end

  test "an issue that could not be made does not fail the ending and is tried again by the next run",
       %{gh: gh} do
    StandInGitHub.fail_write(gh, "POST", @issues, "gh: HTTP 502")
    ended(%{"followUps" => [entry("Flaky")]})

    assert FollowUps.for_ticket(@repo, 12) == [], "nothing is kept as filed"
    assert Enum.any?(comments(gh), &(&1 =~ "could not be filed"))

    StandInGitHub.clear_write_failure(gh, "POST", @issues)
    ended(%{"followUps" => [entry("Flaky")]})

    assert [%{title: "Flaky", number: 501}] = FollowUps.for_ticket(@repo, 12)
    assert length(created(gh)) == 2, "one attempt that failed and one that was made"
  end

  test "the ticket's page lists what was proposed, with where each is", %{gh: _gh} do
    ended(%{
      "followUps" => [
        entry("First gap", %{"requestedLabels" => ["heph:ready"]}),
        entry("Second gap")
      ]
    })

    detail = Read.Tickets.ticket(@repo, 12)

    assert [
             %{
               title: "First gap",
               number: 501,
               url: "https://github.com/#{@repo}/issues/501",
               asked_for: ["heph:ready"]
             },
             %{title: "Second gap", number: 502, asked_for: []}
           ] = detail.follow_ups
  end

  test "a record with none leaves the ticket's list empty", %{gh: _gh} do
    ended(%{})

    assert Read.Tickets.ticket(@repo, 12).follow_ups == []
    assert FollowUps.for_ticket(@repo, 12) == []
  end
end
