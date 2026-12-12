defmodule ControlPlane.Repo.Migrations.KeepWhatTheTicketAimFound do
  use Ecto.Migration

  # What settle found of the ticket's aim for each head of the pull request, by the head's commit:
  # `%{"state" => "pending" | "moved" | "did_not_move" | "unreadable", "text" => ...}`. A head is
  # recorded once. Empty: no aim has been looked at on this workload.
  def change do
    alter table(:workloads) do
      add :aims, :map, default: %{}
    end
  end
end
