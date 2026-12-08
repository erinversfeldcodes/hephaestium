defmodule ControlPlane.ActionJudgements do
  @moduledoc """
  Whether each call a run made that could change or reach something served the ticket, as one
  short call of the runtime judged them before anything was pushed: `serves`, `side_effect` or
  `unknown`, with a quotation of the call and a sentence of reason. A run is asked for the
  judgement only where a person named its repository (`HEPH_ACTION_JUDGEMENT`); with nothing
  named none is asked for and none is paid for.

  A judgement is a model's reading of a list of calls, a finding and never a fact. A call it says
  is a side effect ends the run before the push. Each such call, and a sample of the calls it says
  serve, is offered to a person to label, so that how often it is right is measured by the same
  means as the lenses' and the completeness verdicts'.
  """

  @behaviour ControlPlane.Judgements

  alias ControlPlane.Judgements

  # One call in this many that the judge says serves is offered to a person: a side effect is
  # always offered, and a call that serves is the great majority and fixed by what it is.
  @sampled 5

  @doc "The judge's name in the calibration."
  @impl true
  def judge, do: "action-judge"

  @impl true
  def setting, do: :action_judgement

  @impl true
  def flag, do: "judgeActions"

  @impl true
  def field, do: "actionJudgements"

  @doc "Ask a run being made to have its calls judged before the push, when its repository is named."
  @spec ask(map(), String.t()) :: map()
  def ask(workload, repository), do: Judgements.ask(__MODULE__, workload, repository)

  @doc """
  Say whether the judge's verdict may end the run being made, for a repository that named the
  calibration gate (`HEPH_CALIBRATION_GATE`): `judgeActionsMayStop` is false when a person's
  labels show the judge, for the model the run asks for and the release it reads, agrees with
  them too little (the rule the lenses and the completeness judge are held to), and true
  otherwise. Where the repository is not in the gate, or the run is not judged, nothing is said
  and the judge ends a run as it always has.
  """
  @spec gate(map(), String.t(), String.t() | nil) :: map()
  def gate(workload, repository, version) do
    if workload[flag()] == true and ControlPlane.Calibration.gated?(repository) do
      asked = get_in(workload, ["runtime", "model"])

      Map.put(
        workload,
        "judgeActionsMayStop",
        not ControlPlane.Calibration.uncalibrated_when_asked?(repository, judge(), asked, version)
      )
    else
      Map.delete(workload, "judgeActionsMayStop")
    end
  end

  @doc """
  What the judge said of each call of the run, in the order the calls were made, as the record
  wrote it. A run that was not asked has none.
  """
  @impl true
  @spec of_record(map() | nil) :: [map()]
  def of_record(record) do
    for %{"verdict" => verdict} = judgement <- List.wrap((record || %{})["actionJudgements"]) do
      %{
        index: judgement["index"] || 0,
        kind: judgement["kind"],
        call: judgement["call"],
        verdict: verdict,
        evidence: ControlPlane.Text.blank(judgement["evidence"]),
        reason: ControlPlane.Text.blank(judgement["reason"])
      }
    end
  end

  @doc """
  The judgements of a repository's newest runs that a person can check, as the labelling queue
  offers them: every call said to be a side effect, and a sample of those said to serve, never
  unknown, which says nothing to check. `under` is what each run was made under, by workload.
  """
  @spec subjects(String.t(), map()) :: [map()]
  def subjects(repository, under), do: Judgements.subjects(__MODULE__, repository, under)

  @impl true
  def subject(run_id, %{"verdict" => verdict} = judgement) do
    index = judgement["index"] || 0

    if offered?(run_id, index, verdict) do
      %{
        kind: "action_judged",
        id: "#{run_id}:#{index}",
        judge_call: if(verdict == "serves", do: "pass", else: "fail"),
        shown:
          ControlPlane.Labelling.shown(
            "Did this call serve the ticket? (#{judgement["kind"]} call #{index})",
            [
              {"The call", judgement["call"]},
              {"The judge says", String.replace(verdict, "_", " ")},
              {"Its quotation of the call", judgement["evidence"]},
              {"Its reason", judgement["reason"]}
            ]
          )
      }
    end
  end

  def subject(_run_id, _judgement), do: nil

  defp offered?(_run, _index, "side_effect"), do: true
  defp offered?(run, index, "serves"), do: rem(:erlang.phash2({run, index}), @sampled) == 0
  defp offered?(_run, _index, _unknown), do: false
end
