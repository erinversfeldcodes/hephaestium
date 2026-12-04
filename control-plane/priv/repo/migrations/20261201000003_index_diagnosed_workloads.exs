defmodule ControlPlane.Repo.Migrations.IndexDiagnosedWorkloads do
  use Ecto.Migration

  # The runs diagnosed with a cause in the system, which is few of them, by when they were made.
  # The predicate is written as the queries write it, which is what lets the planner use it.
  def change do
    create index(:workloads, [:inserted_at],
             where: "record->'diagnosis'->>'harness' = 'true'",
             name: :workloads_diagnosed_index
           )
  end
end
