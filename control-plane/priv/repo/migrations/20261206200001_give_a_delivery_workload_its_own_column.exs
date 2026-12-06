defmodule ControlPlane.Repo.Migrations.GiveADeliveryWorkloadItsOwnColumn do
  use Ecto.Migration

  # The workload that carries an epic's integration branch to the default branch was marked by a
  # key of its record that the run record contract does not name, and nothing stopped two of them
  # being made for one epic. The branch is now a column of its own, and the database refuses a
  # second delivery of an epic.
  def up do
    alter table(:workloads) do
      add :assembly_branch, :text
    end

    execute("""
    UPDATE workloads
       SET assembly_branch = record->'assembly'->>'branch',
           record = record - 'assembly'
     WHERE record ? 'assembly'
    """)

    create unique_index(:workloads, [:repository, :ticket_number],
             where: "assembly_branch IS NOT NULL",
             name: :workloads_one_delivery_per_epic
           )
  end

  def down do
    drop index(:workloads, [:repository, :ticket_number], name: :workloads_one_delivery_per_epic)

    execute("""
    UPDATE workloads
       SET record = jsonb_set(coalesce(record, '{}'::jsonb), '{assembly}', jsonb_build_object('branch', assembly_branch))
     WHERE assembly_branch IS NOT NULL
    """)

    alter table(:workloads) do
      remove :assembly_branch
    end
  end
end
