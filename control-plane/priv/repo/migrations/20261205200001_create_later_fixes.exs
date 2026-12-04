defmodule ControlPlane.Repo.Migrations.CreateLaterFixes do
  use Ecto.Migration

  # What happened to a change after the run that delivered it: a revert of it, a bug ticket that
  # names it, or a fix a person made. One row for each, named by what it is (a commit or a ticket
  # number), so that reading the same commit twice never counts it twice.
  def change do
    create table(:later_fixes, primary_key: false) do
      add :repository, :text, primary_key: true
      add :kind, :text, primary_key: true
      add :ref, :text, primary_key: true
      add :delivered_pull_request, :bigint, null: false

      add :workload_id, references(:workloads, type: :binary_id, on_delete: :delete_all),
        null: false

      add :at, :utc_datetime_usec, null: false
      add :detected_at, :utc_datetime_usec, null: false
    end

    create constraint(:later_fixes, :kind_is_known,
             check: "kind in ('revert', 'follow_up_ticket', 'person_fix')"
           )

    create index(:later_fixes, [:workload_id])
  end
end
