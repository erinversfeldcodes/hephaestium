defmodule ControlPlane.AttemptDiff do
  @moduledoc """
  Why two attempts of a ticket differed, read from what each recorded: what it was given (the
  ticket's text as a hash, the earlier attempts it was told of, what started it, the checks or
  findings it was made to fix, the model asked and the configuration) and what came of it (its
  state and reason, its gates, the model that answered, the commit it pushed, what it cost).

  Each field is shown as a list of lines, the same way for both runs. A field is a difference
  when the lines differ, and is named among those that were the same otherwise; a field neither
  run recorded is the same, and is never a difference. Nothing is inferred: the records are not
  asked why a number changed, only whether it did.

  A text is cut to a length a person can read here; the run's own page holds the whole.
  """

  alias ControlPlane.{Workload, WorkloadView, Workloads}

  @cut 1_000

  # The fields, in the order they are shown: what the run was given, then what came of it.
  @fields [
    {"ticket_text", "The ticket's text, as a hash"},
    {"earlier_attempts", "The earlier attempts it was told of"},
    {"answers", "A person's answers it was given"},
    {"trigger", "What started it"},
    {"failures", "The checks it was made to fix"},
    {"model_asked", "The model asked for"},
    {"configuration", "The configuration, as a hash"},
    {"harness", "The Athenaeum release and the base commit"},
    {"limits", "The time and the budget it was given"},
    {"state", "How it ended"},
    {"reason", "Why it ended so"},
    {"gates", "Its gates"},
    {"findings", "The blocking findings its reading made"},
    {"models_answered", "The model or models that answered"},
    {"pushed", "The commit it pushed"},
    {"skills", "The skills it loaded"},
    {"cost", "What it cost"}
  ]

  @doc """
  The differences between two runs of one ticket, by their ids. `:not_found` when either is not
  a run of this ticket, which includes an id that is not one.
  """
  @spec between(String.t(), integer(), String.t(), String.t()) :: {:ok, map()} | :not_found
  def between(repository, number, a_id, b_id) do
    with {:ok, a} <- fetch(repository, number, a_id),
         {:ok, b} <- fetch(repository, number, b_id) do
      rows =
        for {field, label} <- @fields do
          %{field: field, label: label, a: lines(field, a), b: lines(field, b)}
        end

      {differences, same} = Enum.split_with(rows, &(&1.a != &1.b))

      {:ok,
       %{
         a: run(a),
         b: run(b),
         differences: differences,
         same: Enum.map(same, &Map.take(&1, [:field, :label]))
       }}
    else
      _ -> :not_found
    end
  end

  defp fetch(repository, number, id) do
    with {:ok, id} <- Ecto.UUID.cast(id),
         %Workload{repository: ^repository, ticket_number: ^number} = workload <-
           Workloads.get(id) do
      {:ok, workload}
    else
      _ -> :error
    end
  end

  defp run(workload) do
    %{
      id: workload.id,
      kind: ControlPlane.WorkloadKind.of(workload.workload),
      state: workload.state,
      started_at: workload.started_at
    }
  end

  defp lines("ticket_text", w), do: one(WorkloadView.ticket_sha256(w))

  defp lines("earlier_attempts", w) do
    for %{} = attempt <- List.wrap(WorkloadView.request(w)["earlierAttempts"]),
        do: cut("#{attempt["ended"]}: #{attempt["why"]}")
  end

  defp lines("answers", w),
    do: Enum.map(List.wrap(WorkloadView.request(w)["answers"]), &cut(text(&1)))

  defp lines("trigger", w) do
    trigger =
      get_in(WorkloadView.request(w), ["revision", "trigger"]) ||
        get_in(WorkloadView.request(w), ["completeness", "trigger"])

    case trigger do
      %{"kind" => kind} = trigger ->
        detail = trigger["lens"] || trigger["gate"]
        one(if detail, do: "#{kind} (#{detail})", else: kind)

      _ ->
        []
    end
  end

  defp lines("failures", w) do
    for %{"name" => name} = failure <-
          List.wrap(get_in(WorkloadView.request(w), ["revision", "failures"])),
        do: cut("#{name}: #{failure["result"]}")
  end

  defp lines("model_asked", w), do: one(WorkloadView.model_asked(w))
  defp lines("configuration", w), do: one(WorkloadView.record(w)["configurationSha256"])

  defp lines("harness", w) do
    repository = WorkloadView.request(w)["repository"] || %{}

    [repository["athenaeumRev"], repository["baseCommit"]]
    |> Enum.reject(&is_nil/1)
    |> Enum.map(&to_string/1)
  end

  defp lines("limits", w) do
    limits = WorkloadView.request(w)["limits"] || %{}
    budget = limits["budget"] || %{}

    [limits["timeout"], budget["amount"] && "#{budget["amount"]} #{budget["unit"]}"]
    |> Enum.reject(&is_nil/1)
    |> Enum.map(&to_string/1)
  end

  defp lines("state", w), do: one(w.state)
  defp lines("reason", w), do: one(w.reason)

  defp lines("gates", w) do
    for %{"name" => name} = gate <- List.wrap(WorkloadView.record(w)["gates"]),
        do: "#{name}: #{get_in(gate, ["result", "outcome"])}"
  end

  defp lines("findings", w) do
    for %{"blocking" => true} = finding <- WorkloadView.review_findings(w),
        do: cut(to_string(finding["title"] || ""))
  end

  defp lines("models_answered", w),
    do: Enum.map(List.wrap(WorkloadView.record(w)["modelsAnswered"]), &to_string/1)

  defp lines("pushed", w), do: one(WorkloadView.pull_request_commit(w))

  defp lines("skills", w) do
    for %{"name" => name} <- List.wrap(WorkloadView.record(w)["skills"]), do: name
  end

  defp lines("cost", w) do
    for %{"unit" => unit, "amount" => amount} <- List.wrap(WorkloadView.record(w)["costs"]),
        do: "#{amount} #{String.replace_prefix(unit, "COST_UNIT_", "") |> String.downcase()}"
  end

  defp one(nil), do: []
  defp one(""), do: []
  defp one(value), do: [cut(to_string(value))]

  defp text(value) when is_binary(value), do: value
  defp text(%{} = value), do: Jason.encode!(value)
  defp text(value), do: inspect(value)

  defp cut(text) when byte_size(text) > @cut,
    do: String.slice(text, 0, @cut) <> " [cut: the run's own page has the rest]"

  defp cut(text), do: text
end
