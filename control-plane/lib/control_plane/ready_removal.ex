defmodule ControlPlane.ReadyRemoval do
  @moduledoc """
  A ticket whose ready label the control plane has taken off and whose delivery saying so has not
  been heard. The delivery does not say who took it off, so this is how the control plane's own
  removal is told from a person's.
  """
  use Ecto.Schema

  @primary_key false
  schema "ready_removals" do
    field :repository, :string, primary_key: true
    field :ticket_number, :integer, primary_key: true
    field :noted_at, :utc_datetime_usec
  end
end
