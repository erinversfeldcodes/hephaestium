defmodule ControlPlane.SlotIdle do
  @moduledoc "How long, in seconds, a token's slots stood idle on a day: waiting for work, given none."
  use Ecto.Schema

  @primary_key false
  schema "slot_idle" do
    field :device_token_id, :binary_id, primary_key: true
    field :day, :date, primary_key: true
    field :seconds, :integer
  end
end
