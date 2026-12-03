defmodule ControlPlane.Repo.Migrations.RecordClosedTickets do
  use Ecto.Migration

  def up do
    alter table(:workloads) do
      # When the run's ticket was known to have closed. A run with none belongs to a ticket
      # that counts as open once any run of it has been given to be run.
      add :ticket_closed_at, :utc_datetime_usec
      add :exempt_from_limit, :boolean, null: false, default: false
      # How many times a run this control plane started itself was put back after it stopped, so
      # that it is bounded as a worker's run is.
      add :local_resumes, :integer, null: false, default: 0
    end

    # Which of the tickets kept until now are closed is not known here. One with nothing
    # waiting, running or still to be looked at is taken to be, as nothing counted it before.
    execute("""
    UPDATE workloads w SET ticket_closed_at = coalesce(w.settled_at, w.updated_at)
    WHERE NOT EXISTS (
      SELECT 1 FROM workloads o
      WHERE o.repository = w.repository AND o.ticket_number = w.ticket_number
        AND (o.state IN ('queued', 'preparing', 'running', 'gating')
             OR (o.settled_at IS NULL AND o.workload -> 'review' IS NULL))
    )
    """)

    create index(:workloads, [:repository, :ticket_number],
             where: "ticket_closed_at IS NULL",
             name: :workloads_of_open_tickets
           )
  end

  def down do
    drop index(:workloads, [:repository, :ticket_number], name: :workloads_of_open_tickets)

    alter table(:workloads) do
      remove :ticket_closed_at
      remove :exempt_from_limit
      remove :local_resumes
    end
  end
end
