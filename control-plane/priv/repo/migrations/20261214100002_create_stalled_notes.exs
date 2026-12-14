defmodule ControlPlane.Repo.Migrations.CreateStalledNotes do
  use Ecto.Migration

  # A ticket found stalled is told once on the ticket: one row for each ticket and each time its
  # last activity was, so a later pass finds the note made and does not make it again. The row is
  # marked when the ticket moves again, which is when the clearing is told.
  def change do
    create table(:stalled_notes, primary_key: false) do
      add :repository, :string, null: false, primary_key: true
      add :ticket_number, :integer, null: false, primary_key: true
      add :idle_since, :utc_datetime_usec, null: false, primary_key: true
      add :noted_at, :utc_datetime_usec, null: false
      add :cleared_at, :utc_datetime_usec
    end

    create index(:stalled_notes, [:repository, :ticket_number], where: "cleared_at IS NULL")
  end
end
