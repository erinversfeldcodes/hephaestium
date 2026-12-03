defmodule ControlPlane.FindingMark do
  @moduledoc "A person's word that a finding a lens made was wrong. One for each finding."
  use Ecto.Schema

  @primary_key false
  schema "finding_marks" do
    field :workload_id, :binary_id, primary_key: true
    field :finding_key, :string, primary_key: true
    field :marked_by, :string
    field :marked_at, :utc_datetime_usec
  end
end
