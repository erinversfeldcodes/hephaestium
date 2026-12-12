defmodule ControlPlane.Repo.Migrations.KeepWhatAPullRequestWasHandedOverFor do
  use Ecto.Migration

  # What settle handed to a person instead of revising: the checks and the text that says why,
  # and later who answered, with what, and when. Null: nothing was handed over on this workload.
  def change do
    alter table(:workloads) do
      add :hand_over, :map
    end
  end
end
