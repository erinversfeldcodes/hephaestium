defmodule ControlPlane.SkillJudgementsTest do
  @moduledoc """
  Whether a skill a run loaded was followed is judged only where a person named the repository,
  is served beside the skill in the run's provenance, and is offered to a person to label so that
  it is calibrated by the same means as the other judges.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures, only: [made_workload: 0, made_workload: 1, configure_settle: 1]

  alias ControlPlane.Api.Read

  alias ControlPlane.{
    Calibration,
    JudgeLabel,
    Labelling,
    Repo,
    SkillJudgements,
    Workload,
    Workloads
  }

  @repo "erinversfeldcodes/gazebolang"

  defp judged(workload, judgements) do
    Repo.update_all(from(w in Workload, where: w.id == ^workload.id),
      set: [
        state: "completed",
        record: %{
          "provenance" => %{
            "athenaeumTag" => "v1",
            "athenaeumCommit" => String.duplicate("a", 40)
          },
          "skills" => [
            %{"name" => "tdd", "sha256" => "aa", "use" => "USE_LOADED", "path" => "p"},
            %{"name" => "scope", "sha256" => "bb", "use" => "USE_GIVEN", "path" => "q"}
          ],
          "skillJudgements" => judgements
        }
      ]
    )

    Workloads.get(workload.id)
  end

  describe "being asked for" do
    test "is off for every repository until a person names it" do
      refute Map.has_key?(made_workload().workload, "judgeSkills")

      configure_settle(skill_judgement: [])
      refute Map.has_key?(made_workload().workload, "judgeSkills")
    end

    test "is on for a named repository's runs that change code, and not for a repository that is not named" do
      configure_settle(skill_judgement: [@repo])
      assert made_workload().workload["judgeSkills"] == true

      configure_settle(skill_judgement: ["erinversfeldcodes/hephaestium"])
      refute Map.has_key?(made_workload().workload, "judgeSkills")
    end

    test "is asked of a revision too, which changes code as an implementation does" do
      configure_settle(skill_judgement: [@repo])

      assert made_workload(%{"revision" => %{"attempt" => 1}}).workload["judgeSkills"] == true
    end

    test "is not asked of runs that only read, and what an earlier run asked is not carried on" do
      configure_settle(skill_judgement: [@repo])

      for extra <- [
            %{"review" => %{"lens" => "spec", "pullRequestNumber" => "9"}},
            %{"completeness" => %{"skillDocument" => "x"}}
          ] do
        refute Map.has_key?(
                 made_workload(Map.put(extra, "judgeSkills", true)).workload,
                 "judgeSkills"
               )
      end

      configure_settle([])
      refute Map.has_key?(made_workload(%{"judgeSkills" => true}).workload, "judgeSkills")
    end
  end

  describe "being read" do
    test "is served beside each skill the run had, and a skill that was not judged has none" do
      run =
        judged(made_workload(), [
          %{
            "name" => "tdd",
            "use" => "loaded",
            "verdict" => "followed",
            "evidence" => "I wrote the test first."
          }
        ])

      files = Read.Workload.provenance(run).executor.skill_files

      assert %{judgement: %{verdict: "followed", evidence: "I wrote the test first."}} =
               Enum.find(files, &(&1.name == "tdd"))

      assert %{judgement: nil} = Enum.find(files, &(&1.name == "scope"))
    end

    test "says no evidence for a verdict of unknown" do
      run =
        judged(made_workload(), [
          %{"name" => "tdd", "use" => "loaded", "verdict" => "unknown", "evidence" => ""}
        ])

      assert %{judgement: %{verdict: "unknown", evidence: nil}} =
               Enum.find(Read.Workload.provenance(run).executor.skill_files, &(&1.name == "tdd"))
    end

    test "is nothing for a run that was not asked" do
      run = judged(made_workload(), [])
      assert SkillJudgements.of_record(run.record) == %{}
      assert Enum.all?(Read.Workload.provenance(run).executor.skill_files, &(&1.judgement == nil))
    end
  end

  describe "being labelled" do
    test "is offered for each judgement that says followed or not followed, and never for unknown" do
      run =
        judged(made_workload(), [
          %{
            "name" => "tdd",
            "use" => "loaded",
            "verdict" => "followed",
            "evidence" => "I wrote the test first."
          },
          %{
            "name" => "scope",
            "use" => "given",
            "verdict" => "not_followed",
            "evidence" => "Tool call: Bash"
          },
          %{"name" => "other", "use" => "loaded", "verdict" => "unknown", "evidence" => ""}
        ])

      offered =
        for s <- Labelling.subjects(@repo),
            s.kind == "skill_followed",
            do: {s.id, s.judge, s.judge_call}

      assert Enum.sort(offered) ==
               Enum.sort([
                 {"#{run.id}:tdd", "skill-followed", "pass"},
                 {"#{run.id}:scope", "skill-followed", "fail"}
               ])

      item = Enum.find(Labelling.subjects(@repo), &(&1.id == "#{run.id}:tdd"))
      assert item.shown.summary == "Was the skill tdd followed?"

      assert %{label: "Its quotation of the run", text: "I wrote the test first."} in item.shown.details

      assert item.model == "asked:claude-opus-4"
      assert item.version == "v1"
    end

    test "is calibrated by the same measure as the other judges" do
      run =
        judged(made_workload(), [
          %{"name" => "tdd", "use" => "loaded", "verdict" => "followed", "evidence" => "x"},
          %{"name" => "scope", "use" => "given", "verdict" => "followed", "evidence" => "y"}
        ])

      assert :ok = Labelling.label("skill_followed", "#{run.id}:tdd", "pass", "octocat")
      assert :ok = Labelling.label("skill_followed", "#{run.id}:scope", "fail", "octocat")

      assert [%{judge: "skill-followed", n: 2, agreement: 0.5, false_pass: 0.5, false_fail: +0.0}] =
               Calibration.report(@repo).judges

      assert Repo.aggregate(
               from(l in JudgeLabel, where: l.subject_kind == "skill_followed"),
               :count
             ) == 2
    end
  end

  test "the setting is read from the environment as a list of repositories" do
    runtime = Path.expand("../../config/runtime.exs", __DIR__)
    previous = System.get_env("HEPH_SKILL_JUDGEMENT")
    System.put_env("HEPH_SKILL_JUDGEMENT", "o/a, o/b")

    try do
      settle =
        get_in(Config.Reader.read!(runtime, env: :test, target: :host), [:control_plane, :settle])

      assert settle[:skill_judgement] == ["o/a", "o/b"]
    after
      if previous,
        do: System.put_env("HEPH_SKILL_JUDGEMENT", previous),
        else: System.delete_env("HEPH_SKILL_JUDGEMENT")
    end
  end
end
