defmodule ControlPlane.LaterFix do
  @moduledoc """
  A revert, a bug ticket or a person's fix that came after a run delivered a change, linked to
  the run. It is named by its kind and what it is (a commit's sha or a ticket's number) in its
  repository, so the same one is kept once.
  """
  use Ecto.Schema

  @primary_key false
  schema "later_fixes" do
    field :repository, :string, primary_key: true
    field :kind, :string, primary_key: true
    field :ref, :string, primary_key: true
    field :delivered_pull_request, :integer
    field :workload_id, :binary_id
    field :at, :utc_datetime_usec
    field :detected_at, :utc_datetime_usec
  end
end
