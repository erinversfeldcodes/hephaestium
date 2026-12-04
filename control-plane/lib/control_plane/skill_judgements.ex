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

  import Ecto.Query

  alias ControlPlane.{Repo, Workload, WorkloadKind}

  # The kinds of run that change code and so may follow a skill in doing it.
  @changes ["implementation", "revision"]

  @doc "The judge's name in the calibration, for every skill."
  @spec judge() :: String.t()
  def judge, do: "skill-followed"

  @doc "Ask a run being made to have the skills it loaded judged, when its repository is named."
  @spec ask(map(), String.t()) :: map()
  def ask(workload, repository) do
    named = (Application.get_env(:control_plane, :settle) || [])[:skill_judgement] || []

    if repository in named and WorkloadKind.of(workload) in @changes,
      do: Map.put(workload, "judgeSkills", true),
      else: Map.delete(workload, "judgeSkills")
  end

  @doc """
  What each skill the run was judged on says, by the skill's name: the verdict and the quotation.
  A run that was not asked has none.
  """
  @spec of_record(map() | nil) :: %{
          String.t() => %{verdict: String.t(), evidence: String.t() | nil}
        }
  def of_record(record) do
    for %{"name" => name, "verdict" => verdict} = judgement <-
          List.wrap((record || %{})["skillJudgements"]),
        into: %{} do
      {name, %{verdict: verdict, evidence: blank(judgement["evidence"])}}
    end
  end

  defp blank(""), do: nil
  defp blank(text), do: text

  @doc """
  The judgements of a repository's newest runs that a person can check, as the labelling queue
  offers them: followed or not followed, never unknown, which says nothing to check. `under` is
  what each run was made under, by workload.
  """
  @spec subjects(String.t(), map()) :: [map()]
  def subjects(repository, under) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and
            fragment("?->'skillJudgements' IS NOT NULL", w.record) and
            fragment("jsonb_array_length(?->'skillJudgements') > 0", w.record),
        order_by: [desc: w.inserted_at],
        limit: 300,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          judgements: fragment("?->'skillJudgements'", w.record)
        }
    )
    |> Enum.flat_map(fn run ->
      made = under[run.id] || %{model: nil, version: nil}

      for %{"name" => name, "verdict" => verdict} = judgement <- run.judgements,
          verdict in ["followed", "not_followed"] do
        %{
          kind: "skill_followed",
          id: "#{run.id}:#{name}",
          workload: run.id,
          repository: repository,
          ticket: run.ticket,
          judge: judge(),
          judge_call: if(verdict == "followed", do: "pass", else: "fail"),
          model: made.model,
          version: made.version,
          shown:
            ControlPlane.Labelling.shown("Was the skill #{name} followed?", [
              {"The judge says", String.replace(verdict, "_", " ")},
              {"Its quotation of the run", judgement["evidence"]},
              {"How the agent had it", judgement["use"]}
            ])
        }
      end
    end)
  end
end
