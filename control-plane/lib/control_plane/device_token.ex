defmodule ControlPlane.DeviceToken do
  @moduledoc "A token that lets one person's executor claim that person's workloads."

  use Ecto.Schema

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "device_tokens" do
    field :login, :string
    field :name, :string
    field :token_hash, :string, redact: true
    field :last_seen_at, :utc_datetime_usec
    field :revoked_at, :utc_datetime_usec
    # How many workloads the executor said it may run at once, as of its last claim.
    field :slots, :integer, default: 1
    # What the executor said last of its disk: whether it refuses claims under its floor, the
    # bytes free and the floor, and when it said so.
    field :disk_refusing, :boolean, default: false
    field :disk_free_bytes, :integer
    field :disk_floor_bytes, :integer
    field :disk_reported_at, :utc_datetime_usec
    # When it began refusing, and when it last claimed again after refusing.
    field :disk_refusing_since, :utc_datetime_usec
    field :disk_cleared_at, :utc_datetime_usec
    # What the executor said its last clean-up of finished runs' workspaces did: how many it
    # removed, the bytes that freed, and when it said so. Only the last is kept.
    field :cleanup_removed, :integer
    field :cleanup_freed_bytes, :integer
    field :cleanup_at, :utc_datetime_usec

    timestamps(updated_at: false, type: :utc_datetime_usec)
  end
end
