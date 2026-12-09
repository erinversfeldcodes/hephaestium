defmodule ControlPlane.SkillJudgements do
  @moduledoc """
  Whether a skill a run loaded or was given was followed, as one short call of the runtime
  judged it after the run ended: `followed`, `not_followed` or `unknown`, with a quotation of the
  run that shows it. A run is asked for the judgements only where a person named its repository
  (`HEPH_SKILL_JUDGEMENT`); with nothing named none is asked for and none is paid for.

  A judgement is a model's reading of a summary of the run, a finding and never a fact. It is
  served beside the skill in the run's provenance, and each one that says followed or not followed
  is offered to a person to label, so that how often it is right is measured by the same means as
  the lenses' and the completeness verdicts'.
  """

  @behaviour ControlPlane.Judgements

  alias ControlPlane.Judgements

  @doc "The judge's name in the calibration, for every skill."
  @impl true
  def judge, do: "skill-followed"

  @impl true
  def setting, do: :skill_judgement

  @impl true
  def flag, do: "judgeSkills"

  @impl true
  def field, do: "skillJudgements"

  @doc "Ask a run being made to have the skills it loaded judged, when its repository is named."
  @spec ask(map(), String.t()) :: map()
  def ask(workload, repository), do: Judgements.ask(__MODULE__, workload, repository)

  @doc """
  What each skill the run was judged on says, by the skill's name: the verdict and the quotation.
  A run that was not asked has none.
  """
  @impl true
  @spec of_record(map() | nil) :: %{
          String.t() => %{verdict: String.t(), evidence: String.t() | nil}
        }
  def of_record(record) do
    for %{"name" => name, "verdict" => verdict} = judgement <-
          List.wrap((record || %{})["skillJudgements"]),
        into: %{} do
      {name, %{verdict: verdict, evidence: ControlPlane.Text.blank(judgement["evidence"])}}
    end
  end

  @doc """
  The judgements of a repository's newest runs that a person can check, as the labelling queue
  offers them: followed or not followed, never unknown, which says nothing to check. `under` is
  what each run was made under, by workload.
  """
  @spec subjects(String.t(), map()) :: [map()]
  def subjects(repository, under), do: Judgements.subjects(__MODULE__, repository, under)

  @impl true
  def subject(run_id, %{"name" => name, "verdict" => verdict} = judgement)
      when verdict in ["followed", "not_followed"] do
    %{
      kind: "skill_followed",
      id: "#{run_id}:#{name}",
      judge_call: if(verdict == "followed", do: "pass", else: "fail"),
      shown:
        ControlPlane.Labelling.shown("Was the skill #{name} followed?", [
          {"The judge says", String.replace(verdict, "_", " ")},
          {"Its quotation of the run", judgement["evidence"]},
          {"How the agent had it", judgement["use"]}
        ])
    }
  end

  def subject(_run_id, _judgement), do: nil
end
