defmodule ControlPlane.Repo.Migrations.CreateRaisedCauses do
  use Ecto.Migration

  # One row for each cause already proposed as a ticket, so that it is proposed once.
  def change do
    create table(:raised_causes, primary_key: false) do
      add :cause, :string, primary_key: true
      add :repository, :string, null: false
      add :ticket_number, :integer
      add :raised_at, :utc_datetime_usec, null: false
    end
  end
end
