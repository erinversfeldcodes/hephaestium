defmodule ControlPlane.StalledNote do
  @moduledoc """
  The record that a stalled ticket was told on the ticket: one row for each ticket and each time
  its last activity was, so that the next pass finds the note made. It is marked when the clearing
  has been told.
  """

  use Ecto.Schema

  @primary_key false
  schema "stalled_notes" do
    field :repository, :string, primary_key: true
    field :ticket_number, :integer, primary_key: true
    field :idle_since, :utc_datetime_usec, primary_key: true
    field :noted_at, :utc_datetime_usec
    field :cleared_at, :utc_datetime_usec
  end
end
