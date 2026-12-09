defmodule ControlPlane.Repo.Migrations.RecordTheStateOfTheBaseChecksOfAMergedChange do
  use Ecto.Migration

  # Whether the default branch's checks were green or red at the commit a change merged onto
  # (`green`, `red` or `unknown`). Empty for a change not read: an older row, or one not merged.
  def change do
    alter table(:pull_requests) do
      add :base_checks, :text
    end
  end
end
