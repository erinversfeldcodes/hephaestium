defmodule ControlPlane.Repo.Migrations.CreateQueueMoves do
  use Ecto.Migration

  def change do
    # Numbered by the database, as these rows are written without a schema.
    create table(:queue_moves, primary_key: false) do
      add :id, :bigserial, primary_key: true

      add :workload_id, references(:workloads, type: :binary_id, on_delete: :delete_all),
        null: false

      add :login, :string, null: false
      add :from_position, :integer, null: false
      add :to_position, :integer, null: false
      add :moved_at, :utc_datetime_usec, null: false
    end

    # A soak reads the moves of a window.
    create index(:queue_moves, [:moved_at])
    create index(:queue_moves, [:workload_id])
  end
end
