defmodule ControlPlane.Repo.Migrations.CountLocalResumes do
  use Ecto.Migration

  # How many times a run that this control plane started itself was put back after the control
  # plane stopped, so that it is bounded as a worker's run is.
  def change do
    alter table(:workloads) do
      add :local_resumes, :integer, null: false, default: 0
    end
  end
end
