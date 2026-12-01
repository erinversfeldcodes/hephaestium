defmodule ControlPlane.Repo.Migrations.DateReadyRemovals do
  use Ecto.Migration

  # A note whose delivery never came must not be taken for a later person's removal.
  def change do
    alter table(:ready_removals) do
      add :noted_at, :utc_datetime_usec, null: false, default: fragment("now()")
    end
  end
end
