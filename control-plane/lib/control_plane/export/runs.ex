defmodule ControlPlane.Export.Runs do
  @moduledoc """
  The table of runs: one row for each workload, with the state it reached and what it was.

  A run that opened a pull request that merged carries the state of the default branch's checks
  at the commit it merged onto (`base_checks`: `green`, `red` or `unknown`), and
  `left_out_for_base` is true where that is red, as the outcomes leave such a ticket out of the
  comparison of failures.
  """

  alias ControlPlane.{Account, Diagnoses, Text, Workload, WorkloadView}
  alias ControlPlane.Export.Row

  @columns Row.key_columns() ++
             [
               :parent_id,
               :kind,
               :lens,
               :state,
               :runtime,
               :model_given,
               :models_answered,
               :created_at,
               :started_at,
               :finished_at,
               :settled_at,
               :athenaeum_tag,
               :executor_commit,
               :completeness_verdict,
               :pull_request_number,
               :pull_request_commit,
               :base_checks,
               :left_out_for_base,
               :subagents_started
             ]

  @doc "The columns of the table, in order."
  @spec columns() :: [atom()]
  def columns, do: @columns

  @doc "The columns added when the agent's own text is asked for."
  @spec agent_columns() :: [atom()]
  def agent_columns, do: [:reason, :question, :diagnosis, :account, :reached]

  @parts [
    workload: ["ticket", "runtime"],
    present: ["revision", "review", "completeness", "gap"],
    record: [
      "modelsAnswered",
      "completeness",
      "pullRequest",
      "provenance",
      "question",
      "diagnosis",
      "subagentsStarted",
      "reached"
    ]
  ]

  @doc "The parts of a workload's two documents the table reads: the documents are large."
  @spec parts() :: keyword()
  def parts, do: @parts

  @doc "The rows a workload gives: one."
  @spec rows(%Workload{}, boolean()) :: [map()]
  def rows(%Workload{} = w, agent_text), do: [run(w, agent_text)]

  defp run(%Workload{} = w, agent_text) do
    record = w.record || %{}
    document = w.workload || %{}
    provenance = record["provenance"] || %{}
    pull = record["pullRequest"] || %{}

    base_checks = ControlPlane.PullRequests.base_checks(w.repository, pull["number"])

    row =
      Map.merge(Row.keys(w), %{
        parent_id: w.parent_id,
        kind: ControlPlane.WorkloadKind.of(document),
        lens: WorkloadView.lens(w),
        state: w.state,
        runtime: ControlPlane.Ledger.runtime(document),
        model_given: Text.blank(WorkloadView.model_asked(w)),
        models_answered: record["modelsAnswered"],
        created_at: w.inserted_at,
        started_at: w.started_at,
        finished_at: w.finished_at,
        settled_at: w.settled_at,
        athenaeum_tag: Text.blank(provenance["athenaeumTag"]),
        executor_commit: Text.blank(provenance["executorCommit"]),
        completeness_verdict: WorkloadView.completeness_verdict(w),
        pull_request_number: pull["number"],
        pull_request_commit: Text.blank(pull["commit"]),
        base_checks: base_checks,
        left_out_for_base: base_checks == "red",
        subagents_started: ControlPlane.Reached.subagents_started(w)
      })

    if agent_text do
      Map.merge(row, %{
        reason: Row.text(w.reason),
        question: Row.text(record["question"]),
        diagnosis: Row.text(Diagnoses.said(w)),
        account: Row.text(Account.last_message(w.id)),
        reached: ControlPlane.Reached.lines(w)
      })
    else
      row
    end
  end
end
