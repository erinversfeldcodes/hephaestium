defmodule ControlPlane.InteractiveSession do
  @moduledoc """
  One sitting of a person in a run's container after the run ended: who, when it started and
  ended, how long. It has no field for anything that was said, so what a person typed cannot be
  kept here, and `turns_by` can only say the turns were a person's.
  """

  use Ecto.Schema

  @primary_key false
  schema "interactive_sessions" do
    field :workload_id, :binary_id, primary_key: true
    field :started_at, :utc_datetime_usec, primary_key: true
    field :process, :integer, primary_key: true
    field :os_user, :string
    field :github_login, :string
    field :ended_at, :utc_datetime_usec
    field :seconds, :integer
    field :exit_code, :integer
    field :turns_by, :string, default: "person"
    field :reported_at, :utc_datetime_usec
  end
end
