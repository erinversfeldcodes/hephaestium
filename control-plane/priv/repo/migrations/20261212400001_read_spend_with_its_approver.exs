defmodule ControlPlane.Repo.Migrations.ReadSpendWithItsApprover do
  use Ecto.Migration

  # One place that gives every ledger row an approver or an explicit nil. A row written since the
  # column carries its own. A row written before it has none, and is given its workload's at read
  # time: the login on the workload's approval in lower case, or for a review, an evaluation, a
  # gap or a revision that carries none, the approver of the ticket's implementing workload as
  # it stood when this one was made (the rule the ledger applies when it writes a row). A row
  # whose workload is gone has nobody. A view is a query, so no row of the ledger is changed and
  # its append-only triggers stand untouched.
  #
  # The columns are named, not starred, so that the view's columns do not depend on when it was
  # made. A column added to spend_entries later is added to the view in a migration of its own.
  # The four kinds below are the fields that name a kind of workload in the request.
  @columns ~w(id workload_id step kind lens round unit source amount input output
              cache_creation cache_read repository ticket_number epic_number
              pull_request_number branch runtime model occurred_at recorded_at)

  def up do
    columns = Enum.map_join(@columns, ", ", &"e.#{&1}")

    execute """
    CREATE VIEW spend_ledger AS
    SELECT #{columns},
           COALESCE(
             e.approver,
             lower(NULLIF(w.workload->'approval'->>'approvedBy', '')),
             lower(implementing.approver)
           ) AS approver
    FROM spend_entries e
    LEFT JOIN workloads w ON w.id = e.workload_id
    LEFT JOIN LATERAL (
      SELECT i.workload->'approval'->>'approvedBy' AS approver
      FROM workloads i
      WHERE i.repository = w.repository
        AND i.ticket_number = w.ticket_number
        AND i.id <> w.id
        AND i.inserted_at <= w.inserted_at
        AND NOT jsonb_exists_any(i.workload, ARRAY['revision', 'review', 'completeness', 'gap'])
        AND i.workload->'approval'->>'approvedBy' IS NOT NULL
      ORDER BY i.inserted_at DESC, i.id DESC
      LIMIT 1
    ) implementing
      ON jsonb_exists_any(w.workload, ARRAY['revision', 'review', 'completeness', 'gap'])
    """
  end

  def down do
    execute "DROP VIEW spend_ledger"
  end
end
