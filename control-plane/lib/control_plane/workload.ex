defmodule ControlPlane.Workload do
  @moduledoc "A workload, and where it has got to."

  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: false}
  schema "workloads" do
    field :repository, :string
    field :ticket_number, :integer
    field :state, :string, default: "queued"
    field :workload, :map
    field :record, :map
    field :provenance, :map
    field :reason, :string
    field :started_at, :utc_datetime_usec
    field :finished_at, :utc_datetime_usec
    field :settled_at, :utc_datetime_usec
    # When it is due to be given, where a person pinned it, and when it was given.
    field :due_at, :utc_datetime_usec
    field :pin_position, :integer
    field :exempt_from_limit, :boolean, default: false
    field :local_resumes, :integer, default: 0
    field :ticket_closed_at, :utc_datetime_usec
    field :claimed_at, :utc_datetime_usec
    field :reported_at, :utc_datetime_usec
    field :report_url, :string
    field :resumed_for, :utc_datetime_usec
    field :budget_base, :integer, default: 0
    field :reruns, :map, default: %{}
    field :unread_logs, :map, default: %{}
    field :parent_id, :binary_id
    field :answer, :string
    # What settle handed to a person instead of revising, and their answer: names, text, and
    # once answered `answer` ("confirm" or "wrong"), `reason`, `by` and `at`.
    field :hand_over, :map
    # The commits that landed on the base what this run's pull request would have changed, once
    # the pull request changes nothing against it: the ticket is met by another change.
    field :landed_elsewhere, :map
    # What settle found of the ticket's aim for each head of the pull request, by commit.
    field :aims, :map, default: %{}
    # The branch an epic's delivery workload carries to the default branch; nil for every other.
    field :assembly_branch, :string

    timestamps(type: :utc_datetime_usec)
  end
end
