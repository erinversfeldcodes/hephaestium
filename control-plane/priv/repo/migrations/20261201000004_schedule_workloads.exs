defmodule ControlPlane.Repo.Migrations.ScheduleWorkloads do
  use Ecto.Migration

  # When a run is due, the place a person pinned it at, when it was given to be run, which
  # tickets block which, and how long each token's slots stood idle.
  def change do
    alter table(:workloads) do
      add :due_at, :utc_datetime_usec
      add :pin_position, :bigint
      add :claimed_at, :utc_datetime_usec
    end

    # What exists was due when it was made, and was given if it ever left the queue.
    execute "UPDATE workloads SET due_at = inserted_at", ""

    execute "UPDATE workloads SET claimed_at = coalesce(started_at, inserted_at) WHERE state NOT IN ('queued', 'cancelled', 'not_needed')",
            ""

    # Every run has a time it is due, so none is left without: a row written with none is due as it
    # is written, and the control plane writes the time it works out.
    alter table(:workloads) do
      modify :due_at, :utc_datetime_usec,
        null: false,
        default: fragment("now()"),
        from: {:utc_datetime_usec, null: true}
    end

    create index(:workloads, [:due_at], where: "state = 'queued'", name: :workloads_queued_by_due)

    create table(:ticket_blocks, primary_key: false) do
      add :repository, :string, primary_key: true
      add :blocked, :integer, primary_key: true
      add :blocker, :integer, primary_key: true
    end

    # What a claim asks: which tickets does this one block.
    create index(:ticket_blocks, [:repository, :blocker])

    create table(:slot_idle, primary_key: false) do
      add :device_token_id, :binary_id, primary_key: true
      add :day, :date, primary_key: true
      add :seconds, :bigint, null: false
    end
  end
end
