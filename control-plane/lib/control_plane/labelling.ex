defmodule ControlPlane.Labelling do
  @moduledoc """
  The queue a person labels from, and what they say.

  What is offered is what a model judge said that a person can check: each finding a lens
  raised (the judge's call is `fail`: it says something is wrong, and the person says whether it
  is) and each requirement of a completeness verdict (`pass` when it says met, `fail` when it
  says anything else), and each approval a lens gave (the judge's call is `pass`, and the person
  says whether the change should have passed, so that an approval that lets a defect through is
  a false pass, which no finding can show). The next one offered is the first, in an order that is fixed by a hash of
  what it is and so looks random and does not change between visits, that nobody has labelled. A
  labelled one is not offered again, though it may be labelled again by naming it.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{
    ActionJudgements,
    Calibration,
    Findings,
    JudgeLabel,
    Repo,
    SkillJudgements,
    Workload,
    Workloads
  }

  @kinds ~w(finding requirement_verdict skill_followed action_judged lens_approval)

  @doc "The kinds of thing a person may label."
  @spec kinds() :: [String.t()]
  def kinds, do: @kinds

  @doc """
  The next thing to label, and how many are labelled and how many are left, for a repository or
  for every one. `item` is nil when nothing is left.
  """
  @spec next(String.t() | nil) :: %{item: map() | nil, labelled: integer(), remaining: integer()}
  def next(repository \\ nil) do
    subjects = subjects(repository)
    done = labelled_ids(repository)
    {labelled, waiting} = Enum.split_with(subjects, &MapSet.member?(done, {&1.kind, &1.id}))

    %{
      item: waiting |> Enum.sort_by(&order/1) |> List.first(),
      labelled: length(labelled),
      remaining: length(waiting)
    }
  end

  # Fixed by what the thing is, so that the same one comes first however often it is asked for.
  defp order(subject), do: :crypto.hash(:sha256, "#{subject.kind}:#{subject.id}")

  defp labelled_ids(repository) do
    Repo.all(
      from l in JudgeLabel,
        where: ^in_repository(repository),
        select: {l.subject_kind, l.subject_id}
    )
    |> MapSet.new()
  end

  defp in_repository(nil), do: dynamic(true)
  defp in_repository(repository), do: dynamic([l], l.repository == ^repository)

  @doc """
  A person's call on a thing offered: `pass` or `fail`. `:ok` once it is kept, replacing an
  earlier label of the same thing; `{:error, :unknown}` for something that is not on offer,
  `{:error, :bad_call}` for any other word.
  """
  @spec label(String.t(), String.t(), String.t(), String.t()) ::
          :ok | {:error, :unknown | :bad_call}
  def label(kind, id, call, login) do
    cond do
      call not in ["pass", "fail"] ->
        {:error, :bad_call}

      kind not in @kinds ->
        {:error, :unknown}

      true ->
        case Enum.find(subjects(nil), &(&1.kind == kind and &1.id == id)) do
          nil -> {:error, :unknown}
          subject -> keep(subject, call, login)
        end
    end
  end

  defp keep(subject, call, login) do
    row = %{
      subject_kind: subject.kind,
      subject_id: subject.id,
      workload_id: subject.workload,
      repository: subject.repository,
      judge: subject.judge,
      judge_call: subject.judge_call,
      person_call: call,
      labelled_by: login,
      at: DateTime.utc_now(),
      model: subject.model || "",
      version: subject.version || ""
    }

    Repo.insert_all(JudgeLabel, [row],
      on_conflict: {:replace, [:person_call, :labelled_by, :at]},
      conflict_target: [:subject_kind, :subject_id]
    )

    :ok
  end

  # How many of the newest workloads that hold judgements are looked through.
  @looked_through 300

  @doc """
  What a person is shown of a thing: one line that says what it is, and labelled lines of detail,
  those it has. Every kind is shown in this shape so that the page needs to know none of them.
  """
  @spec shown(term(), [{String.t(), term()}]) :: %{summary: String.t(), details: [map()]}
  def shown(summary, details) do
    %{
      summary: to_text(summary),
      details:
        for {label, value} <- details, text = to_text(value), text != "" do
          %{label: label, text: text}
        end
    }
  end

  defp to_text(value) when is_binary(value), do: value
  defp to_text(nil), do: ""
  defp to_text(value), do: inspect(value)

  defp evidence(%{"kind" => kind} = evidence),
    do:
      [kind, evidence["where"], evidence["detail"]]
      |> Enum.filter(&is_binary/1)
      |> Enum.join(": ")

  defp evidence(_), do: nil

  @doc "Everything a person may label, in a repository or in every one."
  @spec subjects(String.t() | nil) :: [map()]
  def subjects(repository) do
    repositories(repository)
    |> Enum.flat_map(fn repository ->
      under = made_under(repository)

      findings(repository, under) ++
        lens_approvals(repository, under) ++
        requirements(repository, under) ++
        SkillJudgements.subjects(repository, under) ++
        ActionJudgements.subjects(repository, under)
    end)
  end

  defp repositories(nil) do
    Repo.all(
      from w in Workload,
        where:
          review?(w.workload) or completeness?(w.workload) or
            fragment("?->'prepushFindings' IS NOT NULL", w.record) or
            fragment("?->'skillJudgements' IS NOT NULL", w.record) or
            fragment("?->'actionJudgements' IS NOT NULL", w.record),
        distinct: true,
        select: w.repository
    )
  end

  defp repositories(repository), do: [repository]

  # The model and release each of the newest judging workloads ran under.
  defp made_under(repository) do
    Repo.all(
      from w in Workload,
        where: w.repository == ^repository,
        order_by: [desc: w.inserted_at],
        limit: ^(@looked_through * 4),
        select:
          {w.id, fragment("?->'runtime'->>'model'", w.workload),
           fragment("?->'modelsAnswered'", w.record),
           fragment("?->>'athenaeumRef'", w.provenance)}
    )
    |> Map.new(fn {id, asked, answered, version} ->
      {id, %{model: Calibration.model_of(asked, answered), version: version}}
    end)
  end

  # Each approval a lens gave to a pull request at a commit, newest first. A lens that approves
  # says nothing a person can see wrong in a list of findings, so the approval itself is offered:
  # the person judges whether the change should have passed that lens.
  defp lens_approvals(repository, under) do
    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and review?(w.workload) and not repeat?(w.provenance) and
            w.state == "completed" and
            fragment("?->'review'->>'verdict' = 'approved'", w.record),
        order_by: [desc: w.inserted_at],
        limit: ^@looked_through,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          lens: fragment("?->'review'->>'lens'", w.record),
          pull_request: fragment("?->'review'->>'pullRequestNumber'", w.workload),
          commit: fragment("?->'review'->>'commit'", w.record)
        }
    )
    |> Enum.map(fn approval ->
      made = under[approval.id] || %{model: nil, version: nil}

      %{
        kind: "lens_approval",
        id: approval.id,
        workload: approval.id,
        repository: repository,
        ticket: approval.ticket,
        judge: approval.lens,
        # A lens that approves says the change passes; the person says whether it should have.
        judge_call: "pass",
        model: made.model,
        version: made.version,
        shown:
          shown(
            "Should pull request ##{approval.pull_request} have passed the #{approval.lens} lens?",
            [
              {"The lens says", "approved"},
              {"At commit", approval.commit}
            ]
          )
      }
    end)
  end

  defp findings(repository, under) do
    repository
    |> Findings.all()
    |> Enum.reverse()
    |> Enum.take(@looked_through * 4)
    |> Enum.map(fn finding ->
      model = under[finding.workload] || %{model: nil, version: nil}

      %{
        kind: "finding",
        id: "#{finding.workload}:#{finding.key}",
        workload: finding.workload,
        repository: repository,
        ticket: finding.ticket,
        judge: finding.lens,
        # A lens that raises a finding says the change fails; the person says whether it does.
        judge_call: "fail",
        model: model.model,
        version: model.version,
        shown:
          shown(finding.title, [
            {"Severity", finding.severity},
            {"Where", finding.location},
            {"Evidence", finding.evidence},
            {"What to revise", finding.revision}
          ])
      }
    end)
  end

  defp requirements(repository, under) do
    [repository]
    |> Workloads.evaluations(workload: [], record: ["completeness"])
    |> Enum.filter(&(&1.state == "completed"))
    |> Enum.take(-@looked_through)
    |> Enum.flat_map(fn evaluation ->
      model = under[evaluation.id] || %{model: nil, version: nil}

      for {requirement, index} <-
            Enum.with_index(get_in(evaluation.record, ["completeness", "requirements"]) || []),
          is_map(requirement) do
        %{
          kind: "requirement_verdict",
          id: "#{evaluation.id}:#{index}",
          workload: evaluation.id,
          repository: repository,
          ticket: evaluation.ticket_number,
          judge: "completeness",
          judge_call: if(requirement["status"] == "met", do: "pass", else: "fail"),
          model: model.model,
          version: model.version,
          shown:
            shown(requirement["text"], [
              {"The verdict says", requirement["status"]},
              {"Settled by", requirement["settled_by"]},
              {"Evidence", evidence(requirement["evidence"])}
            ])
        }
      end
    end)
  end
end
