defmodule ControlPlane.Repo.Migrations.RecordWhatProducedSpend do
  use Ecto.Migration

  # Null on the rows written before: what produced them is not known, and is not guessed.
  def change do
    alter table(:spend_entries) do
      add :runtime, :string
      add :model, :text
    end
  end
end
