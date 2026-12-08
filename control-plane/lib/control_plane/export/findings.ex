defmodule ControlPlane.Export.Findings do
  @moduledoc """
  The table of findings: those a run's lenses made on its own change before the push, and those of a review on the pull request.
  """

  alias ControlPlane.{Finding, Workload, WorkloadView}
  alias ControlPlane.Export.Row

  @columns Row.key_columns() ++
             [
               :source,
               :lens,
               :round,
               :finding_key,
               :severity,
               :blocking,
               :path,
               :line,
               :outcome
             ]

  @doc "The columns of the table, in order."
  @spec columns() :: [atom()]
  def columns, do: @columns

  @doc "The columns added when the agent's own text is asked for."
  @spec agent_columns() :: [atom()]
  def agent_columns, do: [:title, :evidence, :revision]

  @parts [
    workload: ["ticket", "review"],
    present: [],
    record: ["prepushFindings", "review"]
  ]

  @doc "The parts of a workload's two documents the table reads: the documents are large."
  @spec parts() :: keyword()
  def parts, do: @parts

  @doc "The rows a workload gives: one for each finding it made."
  @spec rows(%Workload{}, boolean()) :: [map()]
  def rows(%Workload{} = w, agent_text), do: findings(w, agent_text)

  # The findings a run made: those its lenses made on its own change before the push, and those
  # of a review on the pull request.
  defp findings(%Workload{} = w, agent_text) do
    record = w.record || %{}
    review_lens = WorkloadView.lens(w)

    before_the_push =
      for %{} = finding <- List.wrap(record["prepushFindings"]) do
        finding_row(w, "before the push", finding["lens"], finding["round"], finding, agent_text)
        |> Map.put(:outcome, outcome(finding["outcome"]))
      end

    in_review =
      for %{} = finding <- List.wrap(get_in(record, ["review", "findings"])) do
        finding_row(w, "review", review_lens, nil, finding, agent_text)
      end

    before_the_push ++ in_review
  end

  defp finding_row(w, source, lens, round, finding, agent_text) do
    location = Finding.place(finding["location"])

    row =
      Map.merge(Row.keys(w), %{
        source: source,
        lens: lens,
        round: round,
        finding_key: finding_key(lens, finding["title"], location),
        severity: finding["severity"],
        blocking: finding["blocking"],
        path: location && location.path,
        line: location && location.line,
        outcome: nil
      })

    if agent_text,
      do:
        Map.merge(row, %{
          title: Row.text(finding["title"]),
          evidence: Row.text(finding["evidence"]),
          revision: Row.text(finding["revision"])
        }),
      else: row
  end

  # The same finding, said again, is the same key: by its lens, title and place, and not the
  # round it was said in.
  defp finding_key(lens, title, location) do
    place = location && "#{location.path}:#{location.line}"

    :crypto.hash(:sha256, Enum.join([lens, title, place], "|"))
    |> Base.encode16(case: :lower)
    |> binary_part(0, 16)
  end

  defp outcome("OUTCOME_FIXED"), do: "fixed"

  defp outcome("OUTCOME_REJECTED"), do: "rejected"

  defp outcome(_), do: nil
end
