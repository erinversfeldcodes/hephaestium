defmodule ControlPlane.Repo.Migrations.CreateSloRecords do
  use Ecto.Migration

  # What the service-level indicators are read from where nothing else keeps it: a mark for each
  # five minutes the control plane was running, and the budgets a person has been told of.
  def change do
    create table(:liveness_beats, primary_key: false) do
      add :at, :utc_datetime_usec, primary_key: true
    end

    # One row for each budget and window: the claim that stops the same notice being raised twice.
    create table(:slo_notices, primary_key: false) do
      add :indicator, :string, primary_key: true
      add :period, :bigint, primary_key: true
      add :raised_at, :utc_datetime_usec, null: false
      add :ticket, :string
    end
  end
end
