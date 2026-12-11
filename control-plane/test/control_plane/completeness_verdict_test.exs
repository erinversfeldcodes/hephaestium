defmodule ControlPlane.CompletenessVerdictTest do
  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{CompletenessComment, CompletenessVerdict, Evaluations, Workloads}

  @commit "0123456789abcdef0123456789abcdef01234567"

  defp requirement(text, status, evidence) do
    base = %{"text" => text, "settled_by" => "evidence", "status" => status, "gap" => "see below"}
    if evidence, do: Map.put(base, "evidence", evidence), else: base
  end

  defp met(text),
    do: %{
      "text" => text,
      "settled_by" => "evidence",
      "status" => "met",
      "evidence" => %{
        "kind" => "observed",
        "where" => "the merge commit on main",
        "checked" => true
      }
    }

  defp verdict(overrides) do
    Map.merge(
      %{
        "schema_version" => 0,
        "ticket" => 12,
        "commit" => @commit,
        "verdict" => "met",
        "decides" => "person",
        "decides_because" => "because",
        "epic" => false,
        "requirements" => [met("a")],
        "goal" => %{"status" => "achieved", "why" => "it is"},
        "owed" => [],
        "not_filed" => [],
        "could_not_check" => []
      },
      overrides
    )
  end

  # The verdict gazebolang #95 got: the judge could not read GitHub and said so, and still wrote
  # not met for the three requirements that rested on GitHub, with nothing under them.
  defp the_95_verdict do
    verdict(%{
      "verdict" => "not_met",
      "requirements" => [
        met("the three pins name the commit"),
        requirement("the pull request changed only two files", "not_met", nil),
        requirement("its checks passed", "not_met", nil),
        requirement("the ticket closed by itself", "not_met", nil)
      ],
      "goal" => %{"status" => "not_achieved", "why" => "nothing could be seen"},
      "could_not_check" => [
        "GitHub: no gh in the container, so pull request 89 could not be read"
      ]
    })
  end

  describe "a requirement the judge could not check" do
    test "is not checked, never not met, and the verdict could not be judged" do
      read = CompletenessVerdict.normalise(the_95_verdict())

      assert read["verdict"] == "cannot_judge"

      assert Enum.map(read["requirements"], & &1["status"]) == [
               "met",
               "cannot_judge",
               "cannot_judge",
               "cannot_judge"
             ]

      assert CompletenessVerdict.tally_words(read) == "1 met, 3 not checked"
      assert read["goal"]["status"] == "cannot_judge"
    end

    test "keeps what the model wrote beside what it was read as" do
      read = CompletenessVerdict.normalise(the_95_verdict())

      assert read["written_verdict"] == "not_met"
      assert [%{}, one, %{}, %{}] = read["requirements"]
      assert one["written_status"] == "not_met"
      assert read["goal"]["written_status"] == "not_achieved"
      assert read["could_not_check"] == the_95_verdict()["could_not_check"]
    end

    test "is one whose evidence the verdict lists as out of reach, even with evidence written" do
      not_met =
        requirement("its checks passed", "not_met", %{
          "kind" => "claim",
          "where" => "the checks on pull request 89"
        })

      read =
        CompletenessVerdict.normalise(
          verdict(%{
            "verdict" => "not_met",
            "requirements" => [not_met],
            "could_not_check" => ["the checks on pull request 89 were not readable"]
          })
        )

      assert read["verdict"] == "cannot_judge"
      assert [%{"status" => "cannot_judge", "written_status" => "not_met"}] = read["requirements"]
    end

    test "is not called unmet in the closing comment, which says what was out of reach" do
      text = CompletenessComment.render(CompletenessVerdict.normalise(the_95_verdict()))

      assert text =~ "could not be judged"
      refute text =~ "**not met**"
      assert text =~ "1 met, 3 not checked"
      assert text =~ "no gh in the container"
      assert text =~ "not checked"
    end
  end

  describe "a requirement that is positively not met on evidence that was seen" do
    defp positive,
      do:
        requirement("it logs the line", "not_met", %{
          "kind" => "structure",
          "where" => "lib/guard.ex:41, no line in the error"
        })

    test "keeps the verdict not met, and says which were unmet and which were not checked" do
      written =
        verdict(%{
          "verdict" => "not_met",
          "requirements" => [
            positive(),
            requirement("its checks passed", "not_met", nil),
            met("a")
          ],
          "goal" => %{"status" => "not_achieved", "why" => "one is unmet"},
          "could_not_check" => ["GitHub: no gh"]
        })

      read = CompletenessVerdict.normalise(written)

      assert read["verdict"] == "not_met"
      assert Enum.map(read["requirements"], & &1["status"]) == ["not_met", "cannot_judge", "met"]
      assert CompletenessVerdict.tally_words(read) == "1 met, 1 not met, 1 not checked"
      assert read["goal"]["status"] == "not_achieved"

      text = CompletenessComment.render(read)
      assert text =~ "**not met**"
      assert text =~ "1 met, 1 not met, 1 not checked"
    end

    test "is left as written when nothing else is out of reach" do
      written = verdict(%{"verdict" => "not_met", "requirements" => [positive(), met("a")]})

      assert CompletenessVerdict.normalise(written) == written
    end
  end

  describe "a verdict with nothing unchecked" do
    test "is untouched: a met one, and a not met one" do
      assert verdict(%{}) |> CompletenessVerdict.normalise() == verdict(%{})

      owed =
        verdict(%{"verdict" => "owed", "requirements" => [requirement("later", "owed", nil)]})

      assert CompletenessVerdict.normalise(owed) == owed
    end

    test "says '3 of 4 requirements met' as before" do
      written =
        verdict(%{
          "requirements" => [
            met("a"),
            met("b"),
            met("c"),
            requirement("d", "not_met", %{"kind" => "test", "where" => "t"})
          ]
        })

      assert CompletenessVerdict.tally_words(written) == "3 of 4 requirements met"
    end
  end

  describe "a ticket is closed only on what was read" do
    test "never on a verdict the runtime had to change" do
      closing = verdict(%{"decides" => "evidence", "written_verdict" => "not_met"})
      refute Evaluations.closes?(closing)
      assert Evaluations.closes?(Map.delete(closing, "written_verdict"))

      refute the_95_verdict() |> CompletenessVerdict.normalise() |> Evaluations.closes?()
    end
  end

  describe "keeping a run's record" do
    test "keeps the verdict as the runtime reads it, with what the model wrote beside it" do
      {:ok, created} = Workloads.create(workload())
      Workloads.keep_record(created.id, %{"completeness" => the_95_verdict()})

      kept = Workloads.get(created.id).record["completeness"]
      assert kept["verdict"] == "cannot_judge"
      assert kept["written_verdict"] == "not_met"
      assert Enum.count(kept["requirements"], &(&1["status"] == "cannot_judge")) == 3
    end

    test "leaves a record that is not a verdict as it was" do
      {:ok, created} = Workloads.create(workload())
      Workloads.keep_record(created.id, %{"review" => %{"verdict" => "approved"}})

      assert Workloads.get(created.id).record == %{"review" => %{"verdict" => "approved"}}
    end
  end
end
