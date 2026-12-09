defmodule ControlPlane.Calibration do
  @moduledoc """
  How far a model judge can be trusted, measured against a person's labels.

  A judge is a lens (named by the lens) or the completeness evaluation (`completeness`). Each
  label holds the judge's call and the person's, both `pass` or `fail`. Over the labelled sample
  of a judge:

    * agreement is the share where the two calls are the same;
    * a false pass is the share where the judge said `pass` and the person `fail`;
    * a false fail is the share where the judge said `fail` and the person `pass`.

  All three are shares of the whole sample, and every figure is reported with the sample size,
  because a figure from a few labels says little. They are reported for each judge and again for
  each model and release it was made under, since a change of either makes the earlier labels no
  proof of the new one.

  The same input judged more than once is a measure of its own that needs no person: the share of
  such inputs that the judge did not call the same each time (its flip rate). An input is a lens
  reading one pull request at one commit, or an evaluation of one ticket at one commit of the
  default branch. Where a person names a repository (`HEPH_CALIBRATION_REPEATS`), a bounded
  sample of its inputs is judged again on purpose (`ControlPlane.CalibrationRepeats`), and the
  figure says how many of the inputs it is measured on were judged again on purpose.

  A judge is below its threshold when its sample is at least the minimum and its agreement is
  under the minimum agreement: an agreement exactly at the minimum is not below it. A repository may name (`HEPH_CALIBRATION_GATE`) that a judge below
  its threshold, for the model and release it is judging under, can neither block nor approve alone.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{JudgeLabel, Repo, Workload, WorkloadView, Stats, Config, Text}

  @min_agreement 0.8
  @min_sample 20

  @doc "The minimum agreement and the minimum sample, as set or by default."
  @spec thresholds() :: %{min_agreement: float(), min_sample: pos_integer()}
  def thresholds do
    %{
      min_agreement: Config.get(:settle, :calibration_min_agreement, @min_agreement),
      min_sample: Config.get(:settle, :calibration_min_sample, @min_sample)
    }
  end

  @doc "Whether this repository holds a judge below its threshold to be advisory."
  @spec gated?(String.t()) :: boolean()
  def gated?(repository), do: repository in Config.list(:settle, :calibration_gate)

  @doc """
  What a workload was judged under: the model that answered and the Athenaeum release its text
  was read from. The model that answered is the one the runtime said (`modelsAnswered` of the
  record); where it said none, it is the model the run was asked for, marked `asked:`, because a
  runtime may answer with another and a figure for one model must not be read as another's.
  """
  @spec made_under(%Workload{}) :: %{model: String.t() | nil, version: String.t() | nil}
  def made_under(%Workload{} = workload) do
    %{
      model:
        model_of(
          WorkloadView.model_asked(workload),
          (workload.record || %{})["modelsAnswered"]
        ),
      version: WorkloadView.athenaeum_ref(workload)
    }
  end

  @doc """
  The model a judgement is measured under: the models that answered, in one name, or the model
  asked for with the marker `asked:` where none is known to have answered, or nil with neither.
  """
  @spec model_of(String.t() | nil, [String.t()] | nil) :: String.t() | nil
  def model_of(asked, answered) do
    case answered |> List.wrap() |> Enum.filter(&(is_binary(&1) and &1 != "")) |> Enum.uniq() do
      [] when is_binary(asked) and asked != "" -> "asked:" <> asked
      [] -> nil
      models -> models |> Enum.sort() |> Enum.join("+")
    end
  end

  @doc """
  Whether the judge, under this model and release, may not block or approve alone: the
  repository has the gate on and the judge's sample under them is large enough and agrees with a
  person too little.
  """
  @spec uncalibrated?(String.t(), String.t(), String.t() | nil, String.t() | nil) :: boolean()
  def uncalibrated?(repository, judge, model, version),
    do: gated?(repository) and below_threshold?(repository, judge, [model || ""], version)

  @doc """
  The same for a run that has not been made yet, which knows only the model it is asked for. The
  labels of a run are kept under the model that answered it, or under the asked model marked
  `asked:` where none is known to have answered, so both names are the asked model's.
  """
  @spec uncalibrated_when_asked?(String.t(), String.t(), String.t() | nil, String.t() | nil) ::
          boolean()
  def uncalibrated_when_asked?(repository, judge, asked, version) do
    models = if is_binary(asked) and asked != "", do: [asked, "asked:" <> asked], else: [""]
    gated?(repository) and below_threshold?(repository, judge, models, version)
  end

  defp below_threshold?(repository, judge, models, version) do
    case measure(repository, judge, models, version) do
      %{below_threshold: below} -> below
      nil -> false
    end
  end

  defp measure(repository, judge, models, version) do
    rows =
      Repo.all(
        from l in JudgeLabel,
          where:
            l.repository == ^repository and l.judge == ^judge and
              l.model in ^models and l.version == ^(version || ""),
          select: {l.judge_call, l.person_call}
      )

    if rows == [], do: nil, else: figures(rows)
  end

  @doc """
  What each judge's labels say, for a repository or for all, with the same for each model and
  release, and the flip rate of the inputs judged more than once.
  """
  @spec report(String.t() | nil) :: map()
  def report(repository \\ nil) do
    labels =
      Repo.all(
        from l in JudgeLabel,
          where: ^in_repository(repository),
          select: %{
            judge: l.judge,
            judge_call: l.judge_call,
            person_call: l.person_call,
            model: l.model,
            version: l.version
          }
      )

    flips = flips(repository)
    by_judge = Enum.group_by(labels, & &1.judge)

    judges =
      (Map.keys(by_judge) ++ Map.keys(flips))
      |> Enum.uniq()
      |> Enum.sort()
      |> Enum.map(fn judge ->
        rows = Map.get(by_judge, judge, [])

        judge_figures(judge, rows)
        |> Map.put(:by_version, versions(rows))
        |> Map.put(
          :flip,
          Map.get(flips, judge, %{inputs: 0, flipped: 0, rate: nil, deliberate: 0})
        )
      end)

    %{judges: judges, thresholds: thresholds()}
  end

  defp in_repository(nil), do: dynamic(true)
  defp in_repository(repository), do: dynamic([l], l.repository == ^repository)

  defp judge_figures(judge, rows),
    do: Map.put(figures(Enum.map(rows, &{&1.judge_call, &1.person_call})), :judge, judge)

  defp versions(rows) do
    rows
    |> Enum.group_by(&{&1.model, &1.version})
    |> Enum.sort()
    |> Enum.map(fn {{model, version}, group} ->
      figures(Enum.map(group, &{&1.judge_call, &1.person_call}))
      |> Map.merge(%{model: Text.blank(model), version: Text.blank(version)})
    end)
  end

  # The figures of a sample of `{judge's call, person's call}`.
  defp figures(calls) do
    n = length(calls)
    false_pass = Enum.count(calls, &(&1 == {"pass", "fail"}))
    false_fail = Enum.count(calls, &(&1 == {"fail", "pass"}))
    agreement = Stats.ratio(n - false_pass - false_fail, n)
    %{min_agreement: min_agreement, min_sample: min_sample} = thresholds()

    %{
      n: n,
      agreement: agreement,
      false_pass: Stats.ratio(false_pass, n),
      false_fail: Stats.ratio(false_fail, n),
      enough: n >= min_sample,
      below_threshold: n >= min_sample and agreement < min_agreement
    }
  end

  # Each judge's inputs that were judged more than once, how many were not called the same each
  # time, and how many of the repeated inputs were judged again on purpose (an input is one of
  # them when any of its judgements is a deliberate repeat). Only the verdicts that were reached
  # count: a judgement that failed said nothing.
  defp flips(repository) do
    (reviews(repository) ++ evaluations(repository))
    |> Enum.group_by(&elem(&1, 0))
    |> Map.new(fn {judge, rows} ->
      repeated =
        rows
        |> Enum.group_by(&elem(&1, 1), &{elem(&1, 2), elem(&1, 3)})
        |> Enum.filter(fn {_input, judgements} -> length(judgements) > 1 end)
        |> Enum.map(fn {_input, judgements} ->
          {Enum.map(judgements, &elem(&1, 0)), Enum.any?(judgements, &elem(&1, 1))}
        end)

      flipped = Enum.count(repeated, fn {verdicts, _} -> length(Enum.uniq(verdicts)) > 1 end)

      {judge,
       %{
         inputs: length(repeated),
         flipped: flipped,
         rate: Stats.ratio(flipped, length(repeated)),
         deliberate: Enum.count(repeated, &elem(&1, 1))
       }}
    end)
  end

  @flip_rows 2000

  # `{judge, input, verdict, deliberate?}` for each lens reading that reached a verdict.
  defp reviews(repository) do
    Repo.all(
      from w in Workload,
        where:
          review?(w.workload) and w.state == "completed" and
            fragment("?->'review'->>'verdict' IS NOT NULL", w.record),
        where: ^repo_is(repository),
        order_by: [desc: w.inserted_at],
        limit: @flip_rows,
        select: {
          fragment("?->'review'->>'lens'", w.workload),
          {w.repository, fragment("?->'review'->>'pullRequestNumber'", w.workload),
           fragment("?->'review'->>'lens'", w.workload),
           fragment("?->'repository'->>'baseCommit'", w.workload)},
          fragment("?->'review'->>'verdict'", w.record),
          repeat?(w.provenance)
        }
    )
  end

  # The same for each evaluation of a ticket that reached a verdict.
  defp evaluations(repository) do
    Repo.all(
      from w in Workload,
        where:
          completeness?(w.workload) and w.state == "completed" and
            fragment("?->'completeness'->>'verdict' IS NOT NULL", w.record),
        where: ^repo_is(repository),
        order_by: [desc: w.inserted_at],
        limit: @flip_rows,
        select: {
          "completeness",
          {w.repository, fragment("?->'ticket'->>'number'", w.workload),
           fragment("?->'repository'->>'baseCommit'", w.workload)},
          fragment("?->'completeness'->>'verdict'", w.record),
          repeat?(w.provenance)
        }
    )
  end

  defp repo_is(nil), do: dynamic(true)
  defp repo_is(repository), do: dynamic([w], w.repository == ^repository)
end
