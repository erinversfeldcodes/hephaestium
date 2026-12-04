defmodule ControlPlane.Repo.Migrations.CreateReadyRemovals do
  use Ecto.Migration

  # A ticket whose ready label the control plane has taken off and whose delivery saying so has
  # not been heard. The delivery does not say who took it off, and a note whose delivery never came
  # must not be taken for a later person's removal, so each is dated.
  def change do
    create table(:ready_removals, primary_key: false) do
      add :repository, :string, primary_key: true
      add :ticket_number, :integer, primary_key: true
      add :noted_at, :utc_datetime_usec, null: false, default: fragment("now()")
    end
  end
end
