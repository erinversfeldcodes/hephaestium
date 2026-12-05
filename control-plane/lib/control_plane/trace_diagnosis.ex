defmodule ControlPlane.TraceDiagnosis do
  @moduledoc """
  Where a ticket stands, said from its trace: a category from a fixed list, the sentence that
  follows from it, and the ids of the spans it rests on. It is a table of rules and not a model:
  the first rule that matches the latest run decides, the same tree gives the same answer, and
  every span cited is in the tree. The rules are in ADR 0063 and are numbered here as there.

  Only the latest run is looked at. An older failure that a later run mended is not what the
  ticket is waiting on, and "why did two attempts differ" is a different question, answered by
  `ControlPlane.AttemptDiff`.
  """

  @categories ~w(human_input timed_out gate_failed base_moved runtime_failure review_blocked checks_failed none unknown)

  @not_ended ~w(queued preparing running gating)
  @for_a_cause ~w(review_blocked gate_failed checks_failed base_moved)

  @doc "The categories a diagnosis can name."
  @spec categories() :: [String.t()]
  def categories, do: @categories

  @doc "Diagnose a trace as `TicketTrace.build/2` makes it."
  @spec of(map()) :: %{
          category: String.t(),
          rule: non_neg_integer() | nil,
          said: String.t(),
          cites: [map()]
        }
  def of(%{root: root}) do
    spans = flat(root)
    index = Map.new(spans, &{&1.id, &1})

    case latest_run(spans) do
      nil ->
        result(
          "unknown",
          nil,
          "The ticket has no run in its trace, so there is nothing to read.",
          []
        )

      run ->
        decide(run, index)
    end
  end

  defp flat(span), do: [span | Enum.flat_map(span.children, &flat/1)]

  defp latest_run(spans) do
    spans
    |> Enum.filter(&(&1.kind == "run"))
    |> Enum.max_by(&{DateTime.to_unix(&1.start, :microsecond), &1.id}, fn -> nil end)
  end

  # The first rule that matches the latest run. The numbers are the table's.
  defp decide(run, index) do
    state = run.attributes["heph.workload.state"]
    cause = run.attributes["heph.cause.kind"]
    kind = run.attributes["heph.workload.kind"]
    failed_gates = Enum.filter(run.children, &failed_gate?/1)
    what = "the latest run, a #{kind} run"

    cond do
      state in ["blocked", "cancelled"] ->
        said =
          if state == "blocked",
            do: "#{String.capitalize(what)}, stopped to ask a person a question.",
            else: "#{String.capitalize(what)}, was cancelled by a person."

        result("human_input", 1, said, [run])

      state == "timed_out" ->
        result("timed_out", 2, "#{String.capitalize(what)}, ran out of time.", [run])

      state == "failed" and failed_gates != [] ->
        names = Enum.map_join(failed_gates, ", ", & &1.attributes["heph.gate.name"])

        result(
          "gate_failed",
          3,
          "#{String.capitalize(what)}, failed at the gate #{names}.",
          failed_gates ++ [run]
        )

      state == "failed" and cause == "base_moved" ->
        result(
          "base_moved",
          4,
          "#{String.capitalize(what)}, was made because the base branch moved, and failed.",
          [run]
        )

      state == "failed" ->
        result(
          "runtime_failure",
          5,
          "#{String.capitalize(what)}, failed with no gate that failed: the agent or the executor stopped it.",
          [run]
        )

      kind == "review" and run.attributes["heph.verdict"] in ["needs_revision", "failed"] ->
        lens = run.attributes["heph.review.lens"] || "a lens"
        result("review_blocked", 6, "The review under #{lens} did not approve the change.", [run])

      state in @not_ended and cause in @for_a_cause ->
        parent = index[run.attributes["heph.cause.parent"]]

        result(
          cause,
          7,
          "#{String.capitalize(what)}, is waiting or running because of #{String.replace(cause, "_", " ")}.",
          [run | List.wrap(parent)]
        )

      state in @not_ended or state == "completed" ->
        result("none", 8, "#{String.capitalize(what)}, did not go wrong.", [run])

      true ->
        result(
          "unknown",
          nil,
          "#{String.capitalize(what)}, is #{state}, and no rule says what that means.",
          [run]
        )
    end
  end

  defp failed_gate?(%{kind: "gate", attributes: attributes}),
    do: attributes["heph.gate.outcome"] not in [nil, "passed", "skipped"]

  defp failed_gate?(_), do: false

  defp result(category, rule, said, cites) do
    %{
      category: category,
      rule: rule,
      said: said,
      cites: Enum.map(cites, &%{id: &1.id, name: &1.name})
    }
  end
end
