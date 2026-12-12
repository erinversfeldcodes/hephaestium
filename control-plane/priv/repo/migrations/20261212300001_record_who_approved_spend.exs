defmodule ControlPlane.Repo.Migrations.RecordWhoApprovedSpend do
  use Ecto.Migration

  # Adding a column and an index is not an update or a delete of a row, so the append-only
  # triggers of the ledger stand untouched. Null on the rows written before: who approved them
  # is not known from the row, and is not guessed.
  def change do
    alter table(:spend_entries) do
      add :approver, :text
    end

    create index(:spend_entries, [:approver, :occurred_at])
  end
end
