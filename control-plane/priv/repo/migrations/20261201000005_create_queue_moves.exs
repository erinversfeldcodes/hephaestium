defmodule ControlPlane.Repo.Migrations.CreateQueueMoves do
  use Ecto.Migration

  def change do
    # Numbered by the database, as these rows are written without a schema.
    create table(:queue_moves, primary_key: false) do
      add :id, :bigserial, primary_key: true
      add :workload_id, :binary_id, null: false
      add :login, :string, null: false
      add :from_position, :integer, null: false
      add :to_position, :integer, null: false
      add :moved_at, :utc_datetime_usec, null: false
    end
  end
end
