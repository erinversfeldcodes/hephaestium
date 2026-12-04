defmodule ControlPlane.QueueMove do
  @moduledoc "A person's move of a waiting run, kept for the soak's account of who stepped in."
  use Ecto.Schema

  schema "queue_moves" do
    field :workload_id, :binary_id
    field :login, :string
    field :from_position, :integer
    field :to_position, :integer
    field :moved_at, :utc_datetime_usec
  end
end
