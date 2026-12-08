defmodule ControlPlane.Export.Verdicts do
  @moduledoc """
  The table of verdicts: what each review and each completeness judgement said.
  """

  alias ControlPlane.{Workload, WorkloadView}
  alias ControlPlane.Export.Row

  @columns Row.key_columns() ++
             [
               :kind,
               :lens,
               :verdict,
               :commit,
               :at,
               :findings,
               :blocking_findings,
               :requirements_met,
               :requirements_total
             ]

  @doc "The columns of the table, in order."
  @spec columns() :: [atom()]
  def columns, do: @columns

  @doc "The columns added when the agent's own text is asked for."
  @spec agent_columns() :: [atom()]
  def agent_columns, do: [:notes, :requirements]

  @parts [
    workload: ["ticket", "review"],
    present: [],
    record: ["review", "completeness"]
  ]

  @doc "The parts of a workload's two documents the table reads: the documents are large."
  @spec parts() :: keyword()
  def parts, do: @parts

  @doc "The rows a workload gives: its review's verdict, or its judgement's."
  @spec rows(%Workload{}, boolean()) :: [map()]
  def rows(%Workload{} = w, agent_text), do: verdicts(w, agent_text)

  defp verdicts(%Workload{record: record} = w, agent_text) do
    review =
      case record do
        %{"review" => %{"verdict" => verdict} = review} ->
          findings = for %{} = f <- List.wrap(review["findings"]), do: f

          row =
            Map.merge(Row.keys(w), %{
              kind: "review",
              lens: review["lens"] || WorkloadView.lens(w),
              verdict: verdict,
              commit: review["commit"],
              at: w.finished_at || w.inserted_at,
              findings: length(findings),
              blocking_findings: Enum.count(findings, &(&1["blocking"] == true))
            })

          [if(agent_text, do: Map.put(row, :notes, notes(review["notes"])), else: row)]

        _ ->
          []
      end

    completeness =
      case record do
        %{"completeness" => %{"verdict" => verdict} = judged} ->
          requirements = for %{} = r <- List.wrap(judged["requirements"]), do: r

          row =
            Map.merge(Row.keys(w), %{
              kind: "completeness",
              verdict: verdict,
              commit: judged["commit"],
              at: w.finished_at || w.inserted_at,
              requirements_met: Enum.count(requirements, &(&1["status"] == "met")),
              requirements_total: length(requirements)
            })

          [
            if(agent_text,
              do: Map.put(row, :requirements, requirements(requirements)),
              else: row
            )
          ]

        _ ->
          []
      end

    review ++ completeness
  end

  defp notes(notes), do: notes |> List.wrap() |> Enum.map_join("\n", &Row.text/1)

  defp requirements(requirements),
    do: Enum.map_join(requirements, "\n", &"#{Row.text(&1["text"])} (#{&1["status"]})")
end
