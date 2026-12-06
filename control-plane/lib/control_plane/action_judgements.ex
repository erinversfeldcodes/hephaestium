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

  import Ecto.Query

  alias ControlPlane.{Repo, Workload, WorkloadKind}

  # The kinds of run that change code and so are stopped before they push.
  @changes ["implementation", "revision"]

  # One call in this many that the judge says serves is offered to a person: a side effect is
  # always offered, and a call that serves is the great majority and fixed by what it is.
  @sampled 5

  @doc "The judge's name in the calibration."
  @spec judge() :: String.t()
  def judge, do: "action-judge"

  @doc "Ask a run being made to have its calls judged before the push, when its repository is named."
  @spec ask(map(), String.t()) :: map()
  def ask(workload, repository) do
    named = (Application.get_env(:control_plane, :settle) || [])[:action_judgement] || []

    if repository in named and WorkloadKind.of(workload) in @changes,
      do: Map.put(workload, "judgeActions", true),
      else: Map.delete(workload, "judgeActions")
  end

  @doc """
  What the judge said of each call of the run, in the order the calls were made, as the record
  wrote it. A run that was not asked has none.
  """
  @spec of_record(map() | nil) :: [map()]
  def of_record(record) do
    for %{"verdict" => verdict} = judgement <- List.wrap((record || %{})["actionJudgements"]) do
      %{
        index: judgement["index"] || 0,
        kind: judgement["kind"],
        call: judgement["call"],
        verdict: verdict,
        evidence: blank(judgement["evidence"]),
        reason: blank(judgement["reason"])
      }
    end
  end

  defp blank(""), do: nil
  defp blank(text), do: text

  @doc """
  The judgements of a repository's newest runs that a person can check, as the labelling queue
  offers them: every call said to be a side effect, and a sample of those said to serve, never
  unknown, which says nothing to check. `under` is what each run was made under, by workload.
  """
  @spec subjects(String.t(), map()) :: [map()]
  def subjects(repository, under) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and
            fragment("?->'actionJudgements' IS NOT NULL", w.record) and
            fragment("jsonb_array_length(?->'actionJudgements') > 0", w.record),
        order_by: [desc: w.inserted_at],
        limit: 300,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          judgements: fragment("?->'actionJudgements'", w.record)
        }
    )
    |> Enum.flat_map(fn run ->
      made = under[run.id] || %{model: nil, version: nil}

      for %{"verdict" => verdict} = judgement <- run.judgements,
          index = judgement["index"] || 0,
          offered?(run.id, index, verdict) do
        %{
          kind: "action_judged",
          id: "#{run.id}:#{index}",
          workload: run.id,
          repository: repository,
          ticket: run.ticket,
          judge: judge(),
          judge_call: if(verdict == "serves", do: "pass", else: "fail"),
          model: made.model,
          version: made.version,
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
    end)
  end

  defp offered?(_run, _index, "side_effect"), do: true
  defp offered?(run, index, "serves"), do: rem(:erlang.phash2({run, index}), @sampled) == 0
  defp offered?(_run, _index, _unknown), do: false
end
