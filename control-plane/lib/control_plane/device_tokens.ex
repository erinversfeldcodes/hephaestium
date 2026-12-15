defmodule ControlPlane.DeviceTokens do
  @moduledoc """
  The tokens that let an executor on a person's machine claim that person's workloads.

  A token is made for a login that is signed in and shown to them once: only its SHA-256 is
  kept, so what is stored cannot be used, and a token is high-entropy random bytes, which is
  why a fast hash is enough. It is scoped to the login that asked for it and to nothing else,
  can be revoked by that login at any time, and stops working the moment its login leaves the
  allowlist. A token is never logged, and nothing here puts one in a message.
  """

  import Ecto.Query

  alias ControlPlane.{DeviceToken, ExecutorLink, Repo, WorkloadLease, Config}
  alias ControlPlane.Api.Settings

  @prefix "hdt_"
  @name_limit 80

  @doc """
  Make a token for a login. The token is in the answer and is not recoverable afterwards.
  """
  @spec issue(String.t(), String.t()) ::
          {:ok, %{token: String.t(), record: %DeviceToken{}}} | {:error, :bad_name}
  def issue(login, name) when is_binary(login) and is_binary(name) do
    name = String.trim(name)

    if name == "" or String.length(name) > @name_limit do
      {:error, :bad_name}
    else
      token = @prefix <> Base.url_encode64(:crypto.strong_rand_bytes(32), padding: false)

      record =
        Repo.insert!(%DeviceToken{login: login, name: name, token_hash: hash(token)})

      {:ok, %{token: token, record: record}}
    end
  end

  def issue(_, _), do: {:error, :bad_name}

  @doc """
  The token a request presented, if it is one that works: it exists, it is not revoked, and its
  login is still allowed. Any other is `:error`, whatever the reason, so a caller cannot tell
  them apart.
  """
  @spec authenticate(term(), Settings.t()) :: {:ok, %DeviceToken{}} | :error
  def authenticate(token, settings) when is_binary(token) do
    with true <- String.starts_with?(token, @prefix),
         %DeviceToken{revoked_at: nil} = record <-
           Repo.get_by(DeviceToken, token_hash: hash(token)),
         true <- Settings.allowed?(settings, record.login) do
      {:ok, record}
    else
      _ -> :error
    end
  end

  def authenticate(_, _), do: :error

  @doc "Whether a token still works: it has not been revoked since it was read."
  @spec active?(Ecto.UUID.t()) :: boolean()
  def active?(id),
    do: Repo.exists?(from t in DeviceToken, where: t.id == ^id and is_nil(t.revoked_at))

  @doc """
  Say how many workloads the executor of this token may run at once. A bad number is ignored,
  and an executor that says nothing is one that runs one at a time. Where the operator has set
  how many slots a soak has proved safe (`HEPH_PROVEN_SLOTS`), a worker that declares more is
  counted at that many: parallelism is raised only after a soak passes (`ControlPlane.Soak`).
  """
  @spec slots(%DeviceToken{}, term()) :: :ok
  def slots(%DeviceToken{id: id}, slots) when is_integer(slots) and slots >= 1 and slots <= 64 do
    slots =
      case Config.get(:parallelism, :proven) do
        proven when is_integer(proven) and proven >= 1 -> min(slots, proven)
        _ -> slots
      end

    Repo.update_all(from(t in DeviceToken, where: t.id == ^id and t.slots != ^slots),
      set: [slots: slots]
    )

    :ok
  end

  def slots(_token, _slots), do: :ok

  @doc "How many workloads this token holds a lease on now."
  @spec running(%DeviceToken{}) :: non_neg_integer()
  def running(%DeviceToken{id: id}) do
    now = now()

    Repo.aggregate(
      from(l in WorkloadLease, where: l.token_id == ^id and l.active and l.expires_at > ^now),
      :count
    )
  end

  @doc """
  Keep what the executor says of its disk: that it refuses claims because the free space is under
  its floor, or that it claims again. The control plane cannot see a worker's disk, and a worker
  that claims nothing looks the same as one that is gone.
  """
  @spec disk(%DeviceToken{}, boolean(), non_neg_integer(), non_neg_integer()) :: :ok
  def disk(%DeviceToken{id: id}, refusing, free, floor) do
    now = now()

    was =
      Repo.one(from t in DeviceToken, where: t.id == ^id, select: t.disk_refusing) || false

    # Saying again what it said before moves neither time: refusing began once, and cleared once.
    moved =
      case {was, refusing} do
        {false, true} -> [disk_refusing_since: now, disk_cleared_at: nil]
        {true, false} -> [disk_cleared_at: now]
        _ -> []
      end

    Repo.update_all(from(t in DeviceToken, where: t.id == ^id),
      set:
        [
          disk_refusing: refusing,
          disk_free_bytes: free,
          disk_floor_bytes: floor,
          disk_reported_at: now
        ] ++ moved
    )

    :ok
  end

  @doc """
  Keep what the executor says its last clean-up of finished runs' workspaces did, in place of the
  one before. What it said of its disk is left as it was.
  """
  @spec cleanup(%DeviceToken{}, non_neg_integer(), non_neg_integer()) :: :ok
  def cleanup(%DeviceToken{id: id}, removed, freed) do
    Repo.update_all(from(t in DeviceToken, where: t.id == ^id),
      set: [cleanup_removed: removed, cleanup_freed_bytes: freed, cleanup_at: now()]
    )

    :ok
  end

  @doc "A login's tokens that are not revoked, whatever the case it was written in."
  @spec working(String.t()) :: [%DeviceToken{}]
  def working(login) do
    Repo.all(
      from t in DeviceToken,
        where: fragment("lower(?)", t.login) == ^String.downcase(login) and is_nil(t.revoked_at),
        order_by: [t.name]
    )
  end

  @doc "The tokens, not revoked, whose executor said it refuses claims for want of disk."
  @spec refusing_for_disk() :: [%DeviceToken{}]
  def refusing_for_disk do
    Repo.all(
      from t in DeviceToken,
        where: t.disk_refusing and is_nil(t.revoked_at),
        order_by: [t.login, t.name]
    )
  end

  @doc "Say that the executor of this token is there."
  @spec seen(%DeviceToken{}) :: :ok
  def seen(%DeviceToken{id: id}) do
    Repo.update_all(from(t in DeviceToken, where: t.id == ^id), set: [last_seen_at: now()])
    :ok
  end

  @doc """
  Note that one of the token's slots waited `milliseconds` for work and was given none. A
  worker asks once for each free slot, so these add up to slot-seconds stood idle.
  """
  @spec idled(%DeviceToken{}, non_neg_integer()) :: :ok
  def idled(%DeviceToken{id: id}, milliseconds) do
    seconds = div(milliseconds, 1_000)

    Repo.insert_all(
      ControlPlane.SlotIdle,
      [%{device_token_id: id, day: Date.utc_today(), seconds: seconds}],
      on_conflict: from(i in ControlPlane.SlotIdle, update: [inc: [seconds: ^seconds]]),
      conflict_target: [:device_token_id, :day]
    )

    :ok
  end

  @doc """
  Revoke a token of this login. A login cannot revoke another's. The leases the token holds end
  at once, so what it held is looked after as for any executor that was lost.
  """
  @spec revoke(String.t(), Ecto.UUID.t()) :: :ok | :not_found
  def revoke(login, id) do
    with {:ok, id} <- Ecto.UUID.cast(id),
         {1, _} <-
           Repo.update_all(
             from(t in DeviceToken,
               where: t.id == ^id and t.login == ^login and is_nil(t.revoked_at)
             ),
             set: [revoked_at: now()]
           ) do
      Repo.update_all(from(l in WorkloadLease, where: l.token_id == ^id and l.active),
        set: [expires_at: now()]
      )

      :ok
    else
      _ -> :not_found
    end
  end

  @doc "A login's tokens, newest first, revoked ones included."
  @spec list(String.t()) :: [%DeviceToken{}]
  def list(login),
    do: Repo.all(from t in DeviceToken, where: t.login == ^login, order_by: [desc: t.inserted_at])

  @doc "Whether this token has been there lately and has not been revoked."
  @spec recently_seen?(%DeviceToken{}) :: boolean()
  def recently_seen?(%DeviceToken{revoked_at: nil, last_seen_at: %DateTime{} = seen}) do
    DateTime.diff(now(), seen, :millisecond) <= ExecutorLink.connected_for_ms()
  end

  def recently_seen?(_token), do: false

  @doc """
  Whether an executor of this login has been there lately: one of its tokens, not revoked, has
  claimed within the time a claim waits and a little over. A workload whose approver has none
  waits.
  """
  @spec connected?(String.t(), DateTime.t()) :: boolean()
  def connected?(login, at \\ now()) do
    since = DateTime.add(at, -ExecutorLink.connected_for_ms(), :millisecond)

    Repo.exists?(
      from t in DeviceToken,
        where:
          fragment("lower(?)", t.login) == ^String.downcase(login) and is_nil(t.revoked_at) and
            t.last_seen_at >= ^since
    )
  end

  defp hash(token), do: :crypto.hash(:sha256, token) |> Base.encode16(case: :lower)

  defp now, do: DateTime.utc_now()
end
