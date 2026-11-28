defmodule ControlPlane.Repo.Migrations.AddCancelRequestedToWorkloadLeases do
  use Ecto.Migration

  def change do
    alter table(:workload_leases) do
      add :cancel_requested_by, :string
    end
  end
end
