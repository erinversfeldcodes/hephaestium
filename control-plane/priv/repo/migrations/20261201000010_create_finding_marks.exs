defmodule ControlPlane.Repo.Migrations.CreateFindingMarks do
  use Ecto.Migration

  # A person's word that a finding a lens made was wrong. One for each finding.
  def change do
    create table(:finding_marks, primary_key: false) do
      add :id, :binary_id, primary_key: true
      add :workload_id, :binary_id, null: false
      add :finding_key, :string, null: false
      add :marked_by, :string, null: false
      add :marked_at, :utc_datetime_usec, null: false
    end

    create unique_index(:finding_marks, [:workload_id, :finding_key])
  end
end
