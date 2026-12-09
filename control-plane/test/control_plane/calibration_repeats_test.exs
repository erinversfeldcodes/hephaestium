defmodule ControlPlane.CalibrationRepeatsTest do
  @moduledoc """
  A judge's flip rate is measured on purpose, for the repositories a person names: a bounded
  sample of inputs that were already judged and labelled are judged again, each repeat a
  judgement of the same input that no ticket, pull request or person's label is told of, and
  whose spend is the repository's judge spend.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures, only: [configure_settle: 1]

  alias ControlPlane.{
    Calibration,
    CalibrationRepeats,
    Fixtures,
    JudgeLabel,
    Ledger,
    Repo,
    SpendEntry,
    Tickets,
    Workload,
    Workloads
  }

  @repo "erinversfeldcodes/gazebolang"
  @sha "0123456789abcdef0123456789abcdef01234567"

  setup do
    Application.put_env(:control_plane, :settle, [])
    :ok
  end

  defp repeats_on(extra \\ []) do
    configure_settle(
      [calibration_repeats: [@repo], calibration_repeat_extra: 2, calibration_repeat_subjects: 1] ++
        extra
    )
  end

  # A lens's completed review of pull request `number`, which a person has labelled.
  defp labelled_review(lens, number, opts \\ []) do
    {:ok, created} =
      Fixtures.workload()
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("review", %{
        "pullRequestNumber" => to_string(number),
        "lens" => lens,
        "lensDocument" => "x"
      })
      |> Workloads.create(athenaeum_ref: "v1")

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: Keyword.get(opts, :state, "completed"),
        record: %{
          "review" => %{
            "verdict" => Keyword.get(opts, :verdict, "approved"),
            "commit" => @sha,
            "lens" => lens,
            "findings" => []
          },
          "steps" => [
            %{
              "kind" => "KIND_REVIEW",
              "lens" => lens,
              "costs" => [
                %{
                  "unit" => "COST_UNIT_USD",
                  "amount" => 0.5,
                  "source" => "SOURCE_REPORTED_BY_RUNTIME"
                }
              ]
            }
          ]
        }
      ]
    )

    if Keyword.get(opts, :labelled, true), do: label(created.id)
    created.id
  end

  defp label(workload_id) do
    Repo.insert!(%JudgeLabel{
      subject_kind: "lens_approval",
      subject_id: workload_id,
      workload_id: workload_id,
      repository: @repo,
      judge: "rust",
      judge_call: "pass",
      person_call: "pass",
      labelled_by: "octocat",
      at: DateTime.utc_now(),
      model: "asked:claude-opus-4",
      version: "v1"
    })
  end

  defp repeats_of(id),
    do:
      Repo.all(
        from w in Workload,
          where: fragment("?->>'calibrationRepeatOf' = ?", w.provenance, ^id),
          order_by: w.inserted_at
      )

  defp all_repeats,
    do:
      Repo.all(
        from w in Workload, where: fragment("?->>'calibrationRepeatOf' IS NOT NULL", w.provenance)
      )

  defp finish_repeats do
    Repo.update_all(
      from(w in Workload, where: fragment("?->>'calibrationRepeatOf' IS NOT NULL", w.provenance)),
      set: [state: "completed"]
    )
  end

  describe "with nothing named" do
    test "nothing is judged again, whatever is labelled" do
      labelled_review("rust", 52)

      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}
      assert all_repeats() == []
    end

    test "a repository that is not named is left alone" do
      repeats_on()
      configure_settle(calibration_repeats: ["o/other"], calibration_repeat_extra: 2)
      labelled_review("rust", 52)

      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}
    end
  end

  describe "the job" do
    test "does nothing with nothing named, and asks again for a repository that is named" do
      labelled_review("rust", 52)
      assert :ok = ControlPlane.Jobs.RepeatJudgements.perform(%Oban.Job{})
      assert all_repeats() == []

      repeats_on()
      assert :ok = ControlPlane.Jobs.RepeatJudgements.perform(%Oban.Job{})
      assert length(all_repeats()) == 2
    end
  end

  describe "for a named repository" do
    test "a labelled review is asked again as many times as the setting says, as a copy of the same input" do
      repeats_on()
      original = labelled_review("rust", 52)

      assert CalibrationRepeats.run() == %{subjects: 1, created: 2}

      copies = repeats_of(original)
      assert length(copies) == 2
      source = Workloads.get(original)

      for copy <- copies do
        assert copy.state == "queued"
        assert copy.repository == @repo
        assert copy.id != original
        assert copy.parent_id == nil
        # The input it is given is the same input: only the identity of the workload differs.
        assert Map.delete(copy.workload, "id") == Map.delete(source.workload, "id")
        # It is given to no ticket, so nothing that reads a ticket's workloads finds it.
        assert copy.ticket_number == 0
      end
    end

    test "never more than the stated number of extra judgements of one input, however often it is run" do
      repeats_on(calibration_repeat_subjects: 5)
      original = labelled_review("rust", 52)

      assert %{created: 2} = CalibrationRepeats.run()
      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}
      assert length(repeats_of(original)) == 2
    end

    test "and never more subjects in a run than the stated number" do
      repeats_on()
      first = labelled_review("rust", 52)
      second = labelled_review("spec", 53)

      assert %{subjects: 1, created: 2} = CalibrationRepeats.run()
      # What is in flight is waited for.
      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}

      finish_repeats()

      assert %{subjects: 1, created: 2} = CalibrationRepeats.run()
      assert length(repeats_of(first)) + length(repeats_of(second)) == 4
      assert length(repeats_of(first)) == 2
    end

    test "only an input a person labelled and that reached a verdict, and never a repeat" do
      repeats_on(calibration_repeat_subjects: 10)
      labelled_review("rust", 52, labelled: false)
      labelled_review("spec", 53, state: "failed")
      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}

      original = labelled_review("elixir", 54)
      assert %{subjects: 1, created: 2} = CalibrationRepeats.run()

      finish_repeats()
      for copy <- repeats_of(original), do: label(copy.id)
      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}
    end

    test "an input of a repository that is not named is not asked again" do
      repeats_on()
      configure_settle(calibration_repeats: ["o/other"], calibration_repeat_extra: 2)
      labelled_review("rust", 52)

      assert CalibrationRepeats.run() == %{subjects: 0, created: 0}
    end
  end

  describe "what the repeats are for" do
    test "the flip rate sees them, and says how many inputs it was measured on purpose for" do
      repeats_on()
      original = labelled_review("rust", 52, verdict: "approved")
      CalibrationRepeats.run()

      [one, two] = repeats_of(original)

      for {copy, verdict} <- [{one, "approved"}, {two, "needs_revision"}] do
        Repo.update_all(from(w in Workload, where: w.id == ^copy.id),
          set: [
            state: "completed",
            record: %{"review" => %{"verdict" => verdict, "commit" => @sha, "lens" => "rust"}}
          ]
        )
      end

      assert %{judges: judges} = Calibration.report(@repo)
      rust = Enum.find(judges, &(&1.judge == "rust"))
      assert rust.flip == %{inputs: 1, flipped: 1, rate: 1.0, deliberate: 1}
    end

    test "an input judged twice for another reason is not counted as one judged on purpose" do
      for verdict <- ["approved", "needs_revision"],
          do: labelled_review("spec", 60, verdict: verdict)

      %{judges: judges} = Calibration.report(@repo)
      spec = Enum.find(judges, &(&1.judge == "spec"))
      assert spec.flip == %{inputs: 1, flipped: 1, rate: 1.0, deliberate: 0}
    end

    test "nothing that reads a ticket, a pull request or a person's labels is moved by one" do
      repeats_on()
      original = labelled_review("rust", 52)
      CalibrationRepeats.run()
      [copy | _] = repeats_of(original)

      # It is neither offered to a person to label nor a review of the pull request.
      Repo.update_all(from(w in Workload, where: w.id == ^copy.id),
        set: [
          state: "completed",
          record: %{
            "review" => %{
              "verdict" => "needs_revision",
              "commit" => @sha,
              "lens" => "rust",
              "findings" => [%{"title" => "t", "severity" => "P1", "blocking" => true}]
            }
          }
        ]
      )

      offered = for s <- ControlPlane.Labelling.subjects(@repo), do: s.workload
      refute copy.id in offered
      assert Enum.all?(Workloads.with_findings(@repo, :all), &(&1.id != copy.id))

      # Its ending says nothing on any ticket or pull request: no tracker is asked.
      assert :ok = Tickets.ended(Workloads.get(copy.id))
    end

    test "a repeat still under way, or one that says otherwise, does not change what the pull request's review came to" do
      repeats_on()
      original = labelled_review("rust", 52)
      CalibrationRepeats.run()
      [one, two] = repeats_of(original)

      {:ok, parent} = Workloads.create(Fixtures.workload() |> Map.put("id", Ecto.UUID.generate()))
      asked = %{requested: [], existing: ["rust"], missing: [], unpacked: [], unowned: []}

      # Still queued: the review is not waiting for it.
      assert {:approved, _} =
               ControlPlane.Reviews.assess(Workloads.get(parent.id), "52", @sha, asked)

      # And said differently: the pull request is not held by it.
      for copy <- [one, two] do
        Repo.update_all(from(w in Workload, where: w.id == ^copy.id),
          set: [
            state: "completed",
            record: %{
              "review" => %{
                "verdict" => "needs_revision",
                "commit" => @sha,
                "lens" => "rust",
                "findings" => [
                  %{
                    "severity" => "P1",
                    "blocking" => true,
                    "title" => "t",
                    "evidence" => "e",
                    "revision" => "r",
                    "location" => "a:1"
                  }
                ]
              }
            }
          ]
        )
      end

      assert {:approved, _} =
               ControlPlane.Reviews.assess(Workloads.get(parent.id), "52", @sha, asked)
    end

    test "what one spent is the repository's judge spend and no ticket's" do
      repeats_on()
      original = labelled_review("rust", 52)
      CalibrationRepeats.run()
      [copy | _] = repeats_of(original)

      Repo.update_all(from(w in Workload, where: w.id == ^copy.id),
        set: [
          state: "completed",
          record: %{
            "review" => %{"verdict" => "approved", "commit" => @sha, "lens" => "rust"},
            "steps" => [
              %{
                "kind" => "KIND_REVIEW",
                "lens" => "rust",
                "costs" => [
                  %{
                    "unit" => "COST_UNIT_USD",
                    "amount" => 0.5,
                    "source" => "SOURCE_REPORTED_BY_RUNTIME"
                  }
                ]
              }
            ]
          }
        ]
      )

      assert Ledger.record(Workloads.get(copy.id)) == 1

      assert [%{kind: "review", lens: "rust", repository: @repo, ticket_number: 0, amount: 0.5}] =
               Repo.all(from e in SpendEntry, where: e.workload_id == ^copy.id)
    end
  end
end
