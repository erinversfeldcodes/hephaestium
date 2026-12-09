defmodule ControlPlane.Repo.Migrations.RecordAWorkersDisk do
  use Ecto.Migration

  # A worker under its free-space floor claims nothing and so looks like an absent one; it says
  # when it starts and stops refusing, and what it said last is kept on its token.
  def change do
    alter table(:device_tokens) do
      add :disk_refusing, :boolean, null: false, default: false
      add :disk_free_bytes, :bigint
      add :disk_floor_bytes, :bigint
      add :disk_reported_at, :utc_datetime_usec
    end
  end
end
