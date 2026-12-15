defmodule ControlPlane.Repo.Migrations.KeepAWorkersLastCleanup do
  use Ecto.Migration

  # What the worker said its last clean-up of finished runs' workspaces did: how many it removed,
  # how many bytes that freed, and when. Only the last is kept, beside what it said of its disk. A
  # worker that has said nothing has null here, and is shown as having reported no cleanup.
  def change do
    alter table(:device_tokens) do
      add :cleanup_removed, :integer
      add :cleanup_freed_bytes, :bigint
      add :cleanup_at, :utc_datetime_usec
    end
  end
end
