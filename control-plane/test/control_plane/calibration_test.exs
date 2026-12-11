defmodule ControlPlane.CalibrationTest do
  @moduledoc """
  The model judges are measured against a person's labels: a queue of what they said, the
  agreement, false pass and false fail rates for each judge and each model and release, the
  rate at which the same input is judged differently, and the policy that a judge below its
  threshold cannot block or approve alone (off unless a repository names it).
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures, only: [configure_settle: 1]

  alias ControlPlane.Api.UsedStates
  alias ControlPlane.ApiClient
  alias ControlPlane.{Calibration, Evaluations, Fixtures, JudgeLabel, Labelling, Repo, Reviews}
  alias ControlPlane.{Workload, Workloads}

  @person "octocat"
  @repo "erinversfeldcodes/gazebolang"
  @sha "0123456789abcdef0123456789abcdef01234567"
  @secret String.duplicate("k", 64)

  setup do
    start_supervised!(UsedStates)
    Application.put_env(:control_plane, :settle, [])
    :ok
  end

  defp finding(title),
    do: %{
      "severity" => "P1",
      "blocking" => true,
      "title" => title,
      "evidence" => "it shows",
      "revision" => "change it",
      "location" => "src/a.rs:4"
    }

  # A lens's review of pull request 52 at the head commit, made under this release.
  defp review(lens, verdict, findings \\ [], opts \\ []) do
    answered = Keyword.get(opts, :answered)

    {:ok, created} =
      Fixtures.workload()
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("review", %{"pullRequestNumber" => "52", "lens" => lens, "lensDocument" => "x"})
      |> Workloads.create(athenaeum_ref: Keyword.get(opts, :release, "v1"))

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: Keyword.get(opts, :state, "completed"),
        record:
          %{
            "review" => %{
              "verdict" => verdict,
              "commit" => @sha,
              "lens" => lens,
              "findings" => findings
            }
          }
          |> then(&if(answered, do: Map.put(&1, "modelsAnswered", answered), else: &1))
      ]
    )

    created.id
  end

  # An evaluation of ticket 12 with these requirements, made under this release.
  defp evaluation(requirements, opts \\ []) do
    {:ok, created} =
      Fixtures.workload()
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("completeness", %{"skillDocument" => "x"})
      |> Workloads.create(athenaeum_ref: Keyword.get(opts, :release, "v1"))

    verdict = %{
      "verdict" => Keyword.get(opts, :verdict, "met"),
      "decides" => "evidence",
      "epic" => false,
      "owed" => [],
      "could_not_check" => [],
      "requirements" => requirements
    }

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [state: "completed", record: %{"completeness" => verdict}]
    )

    created.id
  end

  defp met(text),
    do: %{
      "text" => text,
      "status" => "met",
      "settled_by" => "evidence",
      "evidence" => %{"kind" => "test", "where" => "t"}
    }

  defp unmet(text), do: %{met(text) | "status" => "not_met"}

  # `count` labels of a judge under a model and release, each of the calls given.
  defp labels(judge, calls, opts \\ []) do
    {:ok, workload} = Workloads.create(Fixtures.workload() |> Map.put("id", Ecto.UUID.generate()))

    for {{judge_call, person_call}, i} <- Enum.with_index(calls) do
      Repo.insert!(%JudgeLabel{
        subject_kind: "finding",
        subject_id: "#{workload.id}:#{judge}:#{i}:#{Keyword.get(opts, :release, "v1")}",
        workload_id: workload.id,
        repository: @repo,
        judge: judge,
        judge_call: judge_call,
        person_call: person_call,
        labelled_by: @person,
        at: DateTime.utc_now(),
        model: Keyword.get(opts, :model, "asked:claude-opus-4"),
        version: Keyword.get(opts, :release, "v1")
      })
    end
  end

  describe "the model a judgement is measured under" do
    test "is the model that answered, in one name for several, whatever order or repeats they came in" do
      assert Calibration.model_of("asked", ["opus"]) == "opus"
      assert Calibration.model_of("asked", ["opus", "haiku"]) == "haiku+opus"
      assert Calibration.model_of("asked", ["opus", "haiku", "opus"]) == "haiku+opus"
    end

    test "leaves out a name that is empty or not text, and falls back to what was asked for, marked" do
      assert Calibration.model_of("asked", ["", "opus", 7, nil]) == "opus"
      assert Calibration.model_of("asked", [""]) == "asked:asked"
      assert Calibration.model_of("asked", nil) == "asked:asked"
      assert Calibration.model_of("asked", []) == "asked:asked"
    end

    test "is nothing when nothing was asked for or answered" do
      assert Calibration.model_of(nil, nil) == nil
      assert Calibration.model_of("", []) == nil
      assert Calibration.model_of(nil, [""]) == nil
    end

    test "of a workload is what its record says answered, else what its request asked for, with its release" do
      workload = %Workload{
        workload: %{"runtime" => %{"model" => "opus"}},
        record: %{"modelsAnswered" => ["haiku"]},
        provenance: %{"athenaeumRef" => "v7"}
      }

      assert Calibration.made_under(workload) == %{model: "haiku", version: "v7"}

      assert Calibration.made_under(%{workload | record: %{}}) ==
               %{model: "asked:opus", version: "v7"}

      assert Calibration.made_under(%{workload | record: nil, provenance: nil}) ==
               %{model: "asked:opus", version: nil}
    end
  end

  describe "the queue" do
    test "offers the findings the lenses raised and the requirements a verdict judged, each with the judge's call" do
      review("rust", "needs_revision", [finding("an unwrap")])
      evaluation([met("it waits"), unmet("it logs")])

      %{item: item, remaining: 3, labelled: 0} = Labelling.next(@repo)
      assert item.kind in ["finding", "requirement_verdict"]

      all = Labelling.subjects(@repo)

      assert Enum.sort_by(all, & &1.kind)
             |> Enum.map(&{&1.kind, &1.judge, &1.judge_call})
             |> Enum.sort() ==
               [
                 {"finding", "rust", "fail"},
                 {"requirement_verdict", "completeness", "fail"},
                 {"requirement_verdict", "completeness", "pass"}
               ]
    end

    test "does not offer a requirement the judge could not check as one it said fail" do
      unchecked = %{
        "text" => "its checks passed",
        "status" => "cannot_judge",
        "written_status" => "not_met",
        "settled_by" => "evidence",
        "gap" => "no gh"
      }

      # One kept as the model wrote it, before the rule was applied, is read by the rule as well.
      written = %{unchecked | "status" => "not_met"} |> Map.delete("written_status")

      evaluation([met("it waits"), unchecked, unmet("it logs")], verdict: "not_met")
      evaluation([written], verdict: "not_met")

      assert Labelling.subjects(@repo)
             |> Enum.map(&{&1.kind, &1.judge_call, &1.shown.summary})
             |> Enum.sort() == [
               {"requirement_verdict", "fail", "it logs"},
               {"requirement_verdict", "pass", "it waits"}
             ]
    end

    test "offers a lens's approval, with the call pass, so that an approval a person finds wrong is a false pass" do
      review("rust", "approved")

      assert [%{kind: "lens_approval", judge: "rust", judge_call: "pass"} = item] =
               Labelling.subjects(@repo)

      assert :ok = Labelling.label(item.kind, item.id, "fail", @person)

      assert %{judges: [%{judge: "rust", n: 1, false_pass: 1.0, false_fail: +0.0}]} =
               Calibration.report(@repo)
    end

    test "offers a review that reached no verdict, or only asked for a revision, as no approval" do
      review("rust", "needs_revision")
      review("spec", "failed")

      assert Enum.filter(Labelling.subjects(@repo), &(&1.kind == "lens_approval")) == []
    end

    test "offers an approval only of a review that completed, not of one that was cut short after saying it" do
      review("rust", "approved", [], state: "failed")
      review("spec", "approved", [], state: "cancelled")

      assert Enum.filter(Labelling.subjects(@repo), &(&1.kind == "lens_approval")) == []
    end

    test "is the same thing until it is labelled, then the next, and never a labelled one" do
      review("rust", "needs_revision", [finding("a"), finding("b"), finding("c")])

      first = Labelling.next(@repo).item
      assert Labelling.next(@repo).item == first

      assert :ok = Labelling.label(first.kind, first.id, "fail", @person)
      second = Labelling.next(@repo)
      assert second.item.id != first.id
      assert %{labelled: 1, remaining: 2} = second

      for _ <- 1..2 do
        item = Labelling.next(@repo).item
        :ok = Labelling.label(item.kind, item.id, "pass", @person)
      end

      assert %{item: nil, labelled: 3, remaining: 0} = Labelling.next(@repo)
    end

    test "keeps the model and the release the judge ran under with the label" do
      review("rust", "needs_revision", [finding("a")], release: "v7")
      item = Labelling.next(@repo).item
      assert :ok = Labelling.label(item.kind, item.id, "pass", @person)

      assert [
               %{
                 model: "asked:claude-opus-4",
                 version: "v7",
                 judge: "rust",
                 judge_call: "fail",
                 person_call: "pass"
               }
             ] =
               Repo.all(JudgeLabel)
    end

    test "keeps the model that answered where the record says, and the one asked for, marked, where it does not" do
      review("rust", "approved", [], answered: ["claude-opus-4-1"])
      review("spec", "approved")

      models = Map.new(Labelling.subjects(@repo), &{&1.judge, &1.model})
      assert models == %{"rust" => "claude-opus-4-1", "spec" => "asked:claude-opus-4"}
    end

    test "refuses what is not on offer and a call that is not pass or fail" do
      review("rust", "needs_revision", [finding("a")])
      item = Labelling.next(@repo).item

      assert {:error, :unknown} = Labelling.label("finding", "nonsense", "pass", @person)
      assert {:error, :unknown} = Labelling.label("nothing", item.id, "pass", @person)
      assert {:error, :bad_call} = Labelling.label(item.kind, item.id, "maybe", @person)
      assert Repo.aggregate(JudgeLabel, :count) == 0
    end

    test "labelling again replaces the label" do
      review("rust", "needs_revision", [finding("a")])
      item = Labelling.next(@repo).item
      :ok = Labelling.label(item.kind, item.id, "pass", @person)
      :ok = Labelling.label(item.kind, item.id, "fail", "someone-else")

      assert [%{person_call: "fail", labelled_by: "someone-else"}] = Repo.all(JudgeLabel)
    end
  end

  describe "the figures" do
    test "are the agreement, the false passes and the false fails of the sample, with its size, for each judge" do
      # Ten labels: seven agree, two false passes, one false fail.
      labels(
        "rust",
        List.duplicate({"fail", "fail"}, 5) ++
          List.duplicate({"pass", "pass"}, 2) ++
          List.duplicate({"pass", "fail"}, 2) ++ [{"fail", "pass"}]
      )

      labels("completeness", [{"pass", "pass"}])

      %{judges: [completeness, rust]} = Calibration.report(@repo)

      assert %{judge: "rust", n: 10, agreement: 0.7, false_pass: 0.2, false_fail: 0.1} = rust

      assert %{judge: "completeness", n: 1, agreement: 1.0, false_pass: +0.0, false_fail: +0.0} =
               completeness
    end

    test "are given again for each model and release, so a change shows" do
      labels("rust", List.duplicate({"fail", "fail"}, 4), release: "v1")
      labels("rust", List.duplicate({"fail", "pass"}, 2) ++ [{"fail", "fail"}], release: "v2")

      %{judges: [rust]} = Calibration.report(@repo)

      assert [
               %{version: "v1", model: "asked:claude-opus-4", n: 4, agreement: 1.0},
               %{version: "v2", model: "asked:claude-opus-4", n: 3, false_fail: ff}
             ] = rust.by_version

      assert_in_delta ff, 2 / 3, 1.0e-9
      assert rust.n == 7
    end

    test "flag a judge below its threshold only with a large enough sample" do
      configure_settle(calibration_min_agreement: 0.8, calibration_min_sample: 5)
      labels("rust", List.duplicate({"fail", "pass"}, 4))
      assert [%{below_threshold: false, enough: false}] = Calibration.report(@repo).judges

      labels("rust", [{"fail", "pass"}], release: "v1b")
      assert [%{below_threshold: true, enough: true, n: 5}] = Calibration.report(@repo).judges
      assert Calibration.report(@repo).thresholds == %{min_agreement: 0.8, min_sample: 5}
    end

    test "an agreement exactly at the minimum is not below it, and one label less is" do
      configure_settle(calibration_min_agreement: 0.8, calibration_min_sample: 5)

      labels("rust", List.duplicate({"fail", "fail"}, 4) ++ [{"fail", "pass"}])

      assert [%{n: 5, agreement: 0.8, enough: true, below_threshold: false}] =
               Calibration.report(@repo).judges

      labels("rust", [{"fail", "pass"}], release: "v1b")
      assert [%{n: 6, below_threshold: true}] = Calibration.report(@repo).judges
    end

    test "use the stated defaults when nothing is set" do
      assert Calibration.thresholds() == %{min_agreement: 0.8, min_sample: 20}
    end

    test "say how often the same input was judged differently" do
      # The same lens, pull request and commit, judged three times: not the same each time.
      for verdict <- ["approved", "needs_revision", "approved"], do: review("rust", verdict)
      # Another input, judged twice the same.
      for _ <- 1..2, do: review("spec", "approved")
      # Another judged once: not a repeat, so it has no rate.
      review("elixir", "approved")
      # An evaluation of the same ticket at the same commit, twice, differently.
      evaluation([], verdict: "met")
      evaluation([], verdict: "owed")

      judges = Map.new(Calibration.report(@repo).judges, &{&1.judge, &1.flip})

      assert judges["rust"] == %{inputs: 1, flipped: 1, rate: 1.0, deliberate: 0}
      assert judges["spec"] == %{inputs: 1, flipped: 0, rate: +0.0, deliberate: 0}
      assert judges["elixir"] == %{inputs: 0, flipped: 0, rate: nil, deliberate: 0}
      assert judges["completeness"] == %{inputs: 1, flipped: 1, rate: 1.0, deliberate: 0}
    end
  end

  describe "a judge below its threshold" do
    @asked %{requested: [], existing: ["rust"], missing: [], unpacked: [], unowned: []}

    defp below(judge, opts \\ []) do
      configure_settle(
        calibration_gate: Keyword.get(opts, :gate, [@repo]),
        calibration_min_agreement: 0.8,
        calibration_min_sample: 3
      )

      labels(judge, List.duplicate({"fail", "pass"}, 3), opts)
    end

    defp parent do
      {:ok, workload} =
        Workloads.create(Fixtures.workload() |> Map.put("id", Ecto.UUID.generate()))

      Workloads.get(workload.id)
    end

    test "cannot approve alone: nothing blocks and a person must approve" do
      review("rust", "approved")
      below("rust")

      assert {:person_must_approve, lines} = Reviews.assess(parent(), "52", @sha, @asked)
      assert Enum.any?(lines, &(&1 =~ "rust" and &1 =~ "a person must approve"))
    end

    test "cannot block alone: its blocking finding is advisory" do
      review("rust", "needs_revision", [finding("an unwrap")])
      below("rust")

      assert {:person_must_approve, _} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "cannot take another lens's block away: that lens's finding still stands" do
      review("rust", "approved")
      review("spec", "needs_revision", [finding("a gap")])
      below("rust")
      asked = %{@asked | existing: ["rust", "spec"]}

      assert {:revise, [%{lens: "spec"}]} = Reviews.assess(parent(), "52", @sha, asked)
    end

    test "is trusted as it was when the repository has not named the gate" do
      review("rust", "needs_revision", [finding("an unwrap")])
      below("rust", gate: [])

      assert {:revise, [%{lens: "rust"}]} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "is trusted with a sample smaller than the minimum" do
      review("rust", "approved")

      configure_settle(
        calibration_gate: [@repo],
        calibration_min_sample: 4,
        calibration_min_agreement: 0.8
      )

      labels("rust", List.duplicate({"fail", "pass"}, 3))

      assert {:approved, _} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "is trusted under a release nobody has labelled it under" do
      review("rust", "approved", [], release: "v2")
      below("rust", release: "v1")

      assert {:approved, _} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "is trusted exactly at the minimum agreement" do
      review("rust", "approved")

      configure_settle(
        calibration_gate: [@repo],
        calibration_min_sample: 5,
        calibration_min_agreement: 0.8
      )

      labels("rust", List.duplicate({"fail", "fail"}, 4) ++ [{"fail", "pass"}])

      assert {:approved, _} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "is trusted when it agrees enough" do
      review("rust", "approved")

      configure_settle(
        calibration_gate: [@repo],
        calibration_min_sample: 3,
        calibration_min_agreement: 0.8
      )

      labels("rust", List.duplicate({"fail", "fail"}, 3))

      assert {:approved, _} = Reviews.assess(parent(), "52", @sha, @asked)
    end

    test "leaves a ticket open that the completeness verdict would close" do
      id = evaluation([met("it waits")])
      workload = Workloads.get(id)
      verdict = workload.record["completeness"]

      configure_settle(
        calibration_gate: [@repo],
        calibration_min_agreement: 0.8,
        calibration_min_sample: 3
      )

      assert Evaluations.may_close?(workload, verdict)

      labels("completeness", List.duplicate({"pass", "fail"}, 3))
      refute Evaluations.may_close?(workload, verdict)
      assert Evaluations.closes?(verdict)

      configure_settle(
        calibration_gate: [],
        calibration_min_agreement: 0.8,
        calibration_min_sample: 3
      )

      assert Evaluations.may_close?(workload, verdict)
    end
  end

  describe "through the API" do
    defp settings, do: Fixtures.api_settings(@secret, @person)

    defp request(method, path, body \\ nil, opts \\ []),
      do: ApiClient.request(method, path, body, opts, settings(), @person)

    test "the queue and the figures are read behind the login, and a label needs the session and the token" do
      review("rust", "needs_revision", [finding("an unwrap")])

      for path <- ["/api/labels/queue", "/api/calibration"] do
        assert request(:get, path, nil, session: false).status == 401
        assert request(:get, path).status == 200
      end

      conn = request(:get, "/api/labels/queue?repository=#{@repo}")

      assert %{
               "item" => %{
                 "kind" => "finding",
                 "id" => id,
                 "judge" => "rust",
                 "shown" => %{"summary" => "an unwrap"}
               },
               "remaining" => 1
             } =
               Jason.decode!(conn.resp_body)

      body = %{"kind" => "finding", "id" => id, "call" => "pass"}
      assert request(:post, "/api/labels", body, session: false).status == 401
      assert request(:post, "/api/labels", body, csrf: false).status == 403
      assert Repo.aggregate(JudgeLabel, :count) == 0
      assert request(:post, "/api/labels", body).status == 200
      assert [%{labelled_by: @person, person_call: "pass"}] = Repo.all(JudgeLabel)

      assert request(:post, "/api/labels", %{body | "id" => "nonsense"}).status == 404
      assert request(:post, "/api/labels", %{body | "call" => "maybe"}).status == 400
      assert request(:post, "/api/labels", %{"kind" => "finding"}).status == 400

      conn = request(:get, "/api/calibration?repository=#{@repo}")

      assert %{
               "judges" => [
                 %{"judge" => "rust", "n" => 1, "agreement" => +0.0, "false_fail" => 1.0}
               ],
               "thresholds" => %{"min_sample" => 20}
             } =
               Jason.decode!(conn.resp_body)

      assert %{"item" => nil, "labelled" => 1} =
               Jason.decode!(request(:get, "/api/labels/queue?repository=#{@repo}").resp_body)
    end
  end
end
