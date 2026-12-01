defmodule ControlPlane.Repo.Migrations.CreateReadyRemovals do
  use Ecto.Migration

  # A ticket whose ready label the control plane has taken off and whose delivery saying so has
  # not been heard. The delivery does not say who took it off.
  def change do
    create table(:ready_removals, primary_key: false) do
      add :repository, :string, primary_key: true
      add :ticket_number, :integer, primary_key: true
    end
  end
end
