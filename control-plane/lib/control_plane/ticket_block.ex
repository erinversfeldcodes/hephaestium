defmodule ControlPlane.TicketBlock do
  @moduledoc "A ticket that blocks another: the blocked one waits until the blocker closes."
  use Ecto.Schema

  @primary_key false
  schema "ticket_blocks" do
    field :repository, :string, primary_key: true
    field :blocked, :integer, primary_key: true
    field :blocker, :integer, primary_key: true
  end
end
