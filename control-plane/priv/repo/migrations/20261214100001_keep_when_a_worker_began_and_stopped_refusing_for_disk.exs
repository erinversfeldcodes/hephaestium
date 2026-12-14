defmodule ControlPlane.Repo.Migrations.KeepWhenAWorkerBeganAndStoppedRefusingForDisk do
  use Ecto.Migration

  # What a worker said of its disk is kept on its token already. The board also says when it began
  # refusing and when it claimed again, so that a refusal that cleared on its own is still shown.
  def change do
    alter table(:device_tokens) do
      add :disk_refusing_since, :utc_datetime_usec
      add :disk_cleared_at, :utc_datetime_usec
    end
  end
end
