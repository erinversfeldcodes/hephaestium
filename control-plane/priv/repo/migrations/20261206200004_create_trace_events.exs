defmodule ControlPlane.Repo.Migrations.CreateTraceEvents do
  use Ecto.Migration

  # What happened to a ticket or its pull request that no other record keeps: a webhook that named
  # it, a settle pass that found something, and a change in how its checks stood. Each row is one
  # such event, so that the ticket's trace can show it and a missing span is not read as nothing
  # having happened. Rows older than the trace is kept for are pruned with the deliveries.
  def change do
    create table(:trace_events) do
      add :repository, :text, null: false
      add :subject, :text, null: false
      add :number, :bigint, null: false
      add :kind, :text, null: false
      add :detail, :map, null: false, default: %{}
      add :at, :utc_datetime_usec, null: false
    end

    create constraint(:trace_events, :subject_is_known,
             check: "subject in ('ticket', 'pull_request')"
           )

    create index(:trace_events, [:repository, :subject, :number, :at])
  end
end
