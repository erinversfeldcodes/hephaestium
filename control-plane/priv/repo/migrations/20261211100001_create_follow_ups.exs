defmodule ControlPlane.Repo.Migrations.CreateFollowUps do
  use Ecto.Migration

  # One row for each ticket an agent proposed, so that a title is filed once for a ticket. The row
  # is claimed before the issue is made, so two runs ending at once do not both make one, and the
  # issue's number is put in once it exists.
  def change do
    create table(:follow_ups, primary_key: false) do
      add :repository, :string, primary_key: true
      add :ticket_number, :integer, primary_key: true
      add :title_key, :string, primary_key: true
      add :title, :text, null: false
      add :issue_number, :integer
      add :workload_id, :uuid
      add :requested_labels, {:array, :string}, null: false, default: []
      add :proposed_at, :utc_datetime_usec, null: false
    end
  end
end
