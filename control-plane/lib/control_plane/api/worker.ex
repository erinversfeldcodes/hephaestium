defmodule ControlPlane.Api.Worker do
  @moduledoc """
  The routes an executor on a developer's machine uses, all opened by the executor, all behind
  a device token and never a session.

  The transport is a long poll with plain requests: a claim waits for a workload and answers
  when there is one or when the wait ends, and everything the executor says afterwards is a
  `POST`. Nothing is held open for long and nothing is pushed to the machine, so it needs no
  inbound port, and every request is one a proxy or a firewall treats as ordinary web
  traffic. A dropped connection costs one request, which the executor makes again.

  | Route | |
  | --- | --- |
  | `POST /worker/claim` | `{"slots": n}`, how many workloads the executor may run at once (one when it says nothing). The workload to run, as a lease, and the number its first event takes, or 204 when there is none. |
  | `POST /worker/workloads/:id/events` | `{"events": [...]}`: kept in order by the stream's rules. |
  | `POST /worker/workloads/:id/heartbeat` | Keeps the lease while nothing else is sent. The answer says `cancel: true` when a person asked for the workload to be cancelled: the executor stops what it runs and sends how it ended (cancelled) and its record. Events are answered the same way. |
  | `POST /worker/workloads/:id/record` | The run record, at the end. |
  | `POST /worker/workloads/:id/interactive-sessions` | `{"interactiveSessions": [...]}`: what a person did in the run's container after it ended, as the contract's `InteractiveSession`. Accepted from the token that ran the workload, though its lease is let go, and kept once however often it is sent. It holds no words, and a name that could be a credential is dropped. |
  | `POST /worker/workloads/held` | `{"ids": [...]}`: which of those workloads still need the workspace the executor made for them, as `{"held": [...]}`. Those not ended, and those that completed with a pull request not yet settled. The executor clears the others' workspaces after its retention period. |
  | `POST /worker/cleanup` | `{"removed": n, "freedBytes": n}`: what the worker's last clean-up of finished runs' workspaces removed and freed. Only the last is kept, with when, beside what the worker said of its disk; the workers page shows it. A worker that never says it is shown as having reported no cleanup. |
  | `POST /worker/disk` | `{"refusing": bool, "freeBytes": n, "floorBytes": n}`: the worker starts or stops refusing claims because its free disk space is under its floor. Kept on its token with when it began and stopped refusing; the disk alert names it while it refuses, the workers page shows it, and a ticket whose every worker refuses says so as stalled. |
  | `POST /worker/workloads/:id/release` | The operator stopped the executor: the workload is given back, to be queued again or failed as a lapse would decide. |

  A request about a workload the token does not hold, because the lease lapsed, was let go or
  was never its, is 409.
  """

  import Plug.Conn

  alias ControlPlane.{
    Backpressure,
    DeviceTokens,
    ExecutorLink,
    InteractiveSessions,
    Leases,
    Workloads
  }

  @max_body 32_000_000

  # While the database is struggling a claim is turned away before it asks anything of it;
  # the worker waits longer after each refusal.
  def claim(conn, params, settings, token) do
    case Backpressure.wait_seconds() do
      0 ->
        Backpressure.watch(fn -> claim_now(conn, params, settings, token) end)

      seconds ->
        conn
        |> put_resp_header("retry-after", Integer.to_string(seconds))
        |> json(503, %{error: "the database is struggling; try again later"})
    end
  end

  defp claim_now(conn, _params, settings, token) do
    DeviceTokens.seen(token)
    {conn, slots} = slots(conn)
    DeviceTokens.slots(token, slots)
    began = System.monotonic_time(:millisecond)
    deadline = began + ExecutorLink.config(:claim_wait_ms)
    ControlPlane.ClaimWakeups.register()
    wait(conn, token, settings.poll_ms, deadline)
  end

  # How many workloads the executor says it may run at once. A claim with no body, or one that
  # does not say, is an executor that runs one at a time.
  defp slots(conn) do
    case body(conn) do
      {:ok, %{"slots" => slots}, conn} -> {conn, slots}
      {:ok, _, conn} -> {conn, 1}
      :error -> {conn, 1}
    end
  end

  defp wait(conn, token, poll_ms, deadline) do
    cond do
      # Revoked while it waited: it is answered as any request with a revoked token is.
      not DeviceTokens.active?(token.id) ->
        json(conn, 401, %{error: "not authorized"})

      true ->
        case Leases.claim(token) do
          {:ok, workload} ->
            json(conn, 200, %{
              workload: workload.workload,
              lease: %{seconds: ExecutorLink.config(:lease_seconds)},
              # 1 for a workload that has not run; after a lost run the numbering goes on, so
              # what the lost run said stays kept beside what the next one says.
              nextSequence: Leases.next_sequence(workload.id)
            })

          :none ->
            left = deadline - System.monotonic_time(:millisecond)

            if left <= 0 do
              DeviceTokens.seen(token)
              :ok = DeviceTokens.idled(token, ExecutorLink.config(:claim_wait_ms))
              send_resp(conn, 204, "")
            else
              ControlPlane.ClaimWakeups.wait(
                min(ControlPlane.ClaimWakeups.jittered(poll_ms), left)
              )

              wait(conn, token, poll_ms, deadline)
            end
        end
    end
  end

  def events(conn, %{"id" => id}, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, id} <- cast(id),
         {:ok, %{"events" => events}, conn} when is_list(events) <- body(conn) do
      case Leases.ingest(token, id, events) do
        {:ok, count, expires_at} ->
          json(conn, 200, %{
            accepted: count,
            leaseEndsAt: expires_at,
            cancel: Leases.cancel_requested?(id)
          })

        {:error, :not_held} ->
          not_held(conn)

        {:error, {:rule, rule, accepted}} ->
          json(conn, 422, %{error: Atom.to_string(rule), accepted: accepted, failed: true})
      end
    else
      _ -> json(conn, 400, %{error: ~s(a body of {"events": [...]} is needed)})
    end
  end

  def heartbeat(conn, %{"id" => id}, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, id} <- cast(id),
         {:ok, expires_at} <- Leases.heartbeat(token, id) do
      json(conn, 200, %{leaseEndsAt: expires_at, cancel: Leases.cancel_requested?(id)})
    else
      :error -> json(conn, 400, %{error: "not a workload id"})
      {:error, :not_held} -> not_held(conn)
    end
  end

  def record(conn, %{"id" => id}, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, id} <- cast(id),
         {:ok, %{} = record, conn} <- body(conn) do
      case Leases.finish(token, id, record) do
        :ok -> json(conn, 200, %{kept: true})
        {:error, :not_held} -> not_held(conn)
      end
    else
      _ -> json(conn, 400, %{error: "the record must be a JSON object"})
    end
  end

  def interactive_sessions(conn, %{"id" => id}, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, id} <- cast(id),
         {:ok, %{"interactiveSessions" => sessions}, conn} <- body(conn) do
      case InteractiveSessions.report(token, id, sessions) do
        {:ok, kept} -> json(conn, 200, %{kept: kept})
        {:error, :not_held} -> not_held(conn)
        {:error, :invalid} -> bad_sittings(conn)
      end
    else
      _ -> bad_sittings(conn)
    end
  end

  defp bad_sittings(conn),
    do:
      json(conn, 400, %{
        error:
          ~s(a body of {"interactiveSessions": [...]} of at most 100 sittings, each with startedAt and endedAt as times, is needed)
      })

  def disk(conn, _params, _settings, token) do
    DeviceTokens.seen(token)

    case body(conn) do
      {:ok, %{"refusing" => refusing, "freeBytes" => free, "floorBytes" => floor}, conn}
      when is_boolean(refusing) and is_integer(free) and free >= 0 and is_integer(floor) and
             floor >= 0 ->
        :ok = DeviceTokens.disk(token, refusing, free, floor)
        json(conn, 200, %{recorded: true})

      _ ->
        json(conn, 400, %{
          error: ~s(a body of {"refusing": bool, "freeBytes": n, "floorBytes": n} is needed)
        })
    end
  end

  def cleanup(conn, _params, _settings, token) do
    DeviceTokens.seen(token)

    case body(conn) do
      {:ok, %{"removed" => removed, "freedBytes" => freed}, conn}
      when is_integer(removed) and removed >= 0 and is_integer(freed) and freed >= 0 ->
        :ok = DeviceTokens.cleanup(token, removed, freed)
        json(conn, 200, %{recorded: true})

      _ ->
        json(conn, 400, %{error: ~s(a body of {"removed": n, "freedBytes": n} is needed)})
    end
  end

  def held(conn, _params, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, %{"ids" => ids}, conn} when is_list(ids) <- body(conn),
         {:ok, ids} <- cast_all(ids) do
      json(conn, 200, %{held: Workloads.held(ids)})
    else
      _ -> json(conn, 400, %{error: ~s(a body of {"ids": [...]} of workload ids is needed)})
    end
  end

  defp cast_all(ids) do
    Enum.reduce_while(ids, {:ok, []}, fn id, {:ok, cast} ->
      case cast(id) do
        {:ok, id} -> {:cont, {:ok, [id | cast]}}
        :error -> {:halt, :error}
      end
    end)
  end

  def release(conn, %{"id" => id}, _settings, token) do
    DeviceTokens.seen(token)

    with {:ok, id} <- cast(id),
         {:ok, result} <- Leases.give_back(token, id) do
      json(conn, 200, %{result: Atom.to_string(result)})
    else
      :error -> json(conn, 400, %{error: "not a workload id"})
      {:error, :not_held} -> not_held(conn)
    end
  end

  defp body(conn) do
    with {:ok, text, conn} <- read_body(conn, length: @max_body),
         {:ok, decoded} <- Jason.decode(text) do
      {:ok, decoded, conn}
    else
      _ -> :error
    end
  end

  defp cast(id) do
    case Ecto.UUID.cast(id) do
      {:ok, id} -> {:ok, id}
      :error -> :error
    end
  end

  defp not_held(conn),
    do: json(conn, 409, %{error: "this token does not hold the workload"})

  defp json(conn, status, body) do
    conn |> put_resp_content_type("application/json") |> send_resp(status, Jason.encode!(body))
  end
end
