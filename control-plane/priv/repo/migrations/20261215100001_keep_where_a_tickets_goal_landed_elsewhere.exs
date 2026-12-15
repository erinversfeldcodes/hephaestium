defmodule ControlPlane.Repo.Migrations.KeepWhereATicketsGoalLandedElsewhere do
  use Ecto.Migration

  # A ticket whose own pull request was made redundant by another change is told apart from one
  # that failed: the run keeps the commits that landed the goal, and nothing when none did.
  def change do
    alter table(:workloads) do
      add :landed_elsewhere, :map
    end
  end
end
