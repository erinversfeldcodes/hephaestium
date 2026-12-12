defmodule ControlPlane.Repo.Migrations.CreateInteractiveSessions do
  use Ecto.Migration

  # What a person did in a run after it ended, one row for each sitting, as the worker that holds
  # the run reports it. A sitting is named by the run, when it started and the process of the
  # command that made it, so that a report sent twice, or from two places, is one row. There is no
  # column for what was said: only who, when and for how long.
  def change do
    create table(:interactive_sessions, primary_key: false) do
      add :workload_id, references(:workloads, type: :binary_id, on_delete: :delete_all),
        primary_key: true

      add :started_at, :utc_datetime_usec, primary_key: true
      add :process, :bigint, primary_key: true
      add :os_user, :text
      add :github_login, :text
      add :ended_at, :utc_datetime_usec, null: false
      add :seconds, :bigint, null: false
      add :exit_code, :integer
      add :turns_by, :text, null: false, default: "person"
      add :reported_at, :utc_datetime_usec, null: false
    end

    create constraint(:interactive_sessions, :turns_are_a_persons, check: "turns_by = 'person'")
  end
end
