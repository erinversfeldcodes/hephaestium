defmodule ControlPlane.InteractiveSessions do
  @moduledoc """
  What a person did in a run after it ended, as the worker that holds the run reports it.

  The run's record was sent when it ended and its lease let go, so a sitting after that is a
  report of its own, and is kept in its own table. Only the worker that ran the run may report
  it. A sitting is kept once however often it is sent, by when it started and the process that
  made it.

  Only the fields of the contract's `InteractiveSession` are read, and each is checked: a name
  that is not shaped as a name, or that looks like a credential, is not kept, and the turns are a
  person's whatever the report says. What a person typed has no place to go, here or in what is
  shown.
  """

  import Ecto.Query

  alias ControlPlane.{DeviceToken, InteractiveSession, Repo, WorkloadLease}

  # What the start of a credential looks like. A value that starts so is not a name.
  @token_starts ~w(hdt_ ghp_ ghs_ gho_ ghu_ github_pat_ sk-)
  @longest_user 32
  @longest_login 39
  @most 100

  @doc """
  Keep the sittings a worker reports for a run it ran. `{:error, :not_held}` when the token is
  not the one that ran it, and `{:error, :invalid}` when the body is not a list of sittings, or
  one of them has no times to read: nothing is kept then.
  """
  @spec report(%DeviceToken{}, Ecto.UUID.t(), term()) ::
          {:ok, non_neg_integer()} | {:error, :not_held | :invalid}
  def report(%DeviceToken{id: token_id}, workload_id, sessions) do
    case Repo.get(WorkloadLease, workload_id) do
      %WorkloadLease{token_id: ^token_id} -> keep(workload_id, sessions)
      _ -> {:error, :not_held}
    end
  end

  defp keep(workload_id, sessions) when is_list(sessions) and length(sessions) <= @most do
    case read_all(sessions) do
      {:ok, rows} ->
        now = DateTime.utc_now()
        rows = Enum.map(rows, &Map.merge(&1, %{workload_id: workload_id, reported_at: now}))

        Repo.insert_all(InteractiveSession, rows, on_conflict: :nothing)
        {:ok, length(rows)}

      :error ->
        {:error, :invalid}
    end
  end

  defp keep(_, _), do: {:error, :invalid}

  defp read_all(sessions) do
    Enum.reduce_while(sessions, {:ok, []}, fn session, {:ok, rows} ->
      case read(session) do
        {:ok, row} -> {:cont, {:ok, [row | rows]}}
        :error -> {:halt, :error}
      end
    end)
  end

  defp read(%{} = session) do
    with {:ok, started} <- time(session["startedAt"]),
         {:ok, ended} <- time(session["endedAt"]) do
      {:ok,
       %{
         started_at: started,
         ended_at: ended,
         process: whole(session["process"], 4_294_967_295),
         seconds: whole(session["seconds"], 31_536_000_000),
         exit_code: exit_code(session["exitCode"]),
         os_user: name(session["osUser"], @longest_user, ~r/\A[A-Za-z0-9._-]+\z/),
         github_login: name(session["githubLogin"], @longest_login, ~r/\A[A-Za-z0-9-]+\z/),
         turns_by: "person"
       }}
    end
  end

  defp read(_), do: :error

  defp time(text) when is_binary(text) do
    case DateTime.from_iso8601(text) do
      {:ok, at, _} -> {:ok, %{at | microsecond: {elem(at.microsecond, 0), 6}}}
      _ -> :error
    end
  end

  defp time(_), do: :error

  defp whole(value, _most) when is_integer(value) and value < 0, do: 0
  defp whole(value, most) when is_integer(value), do: min(value, most)

  defp whole(value, most) when is_binary(value) do
    case Integer.parse(value) do
      {number, ""} -> whole(number, most)
      _ -> 0
    end
  end

  defp whole(_, _), do: 0

  defp exit_code(code) when is_integer(code) and code >= -2_147_483_648 and code <= 2_147_483_647,
    do: code

  defp exit_code(_), do: nil

  defp name(value, longest, shape) when is_binary(value) do
    if String.length(value) <= longest and Regex.match?(shape, value) and
         not Enum.any?(@token_starts, &String.starts_with?(value, &1)),
       do: value
  end

  defp name(_, _, _), do: nil

  @doc "The sittings of a run, in the order they started, as the run's page reads them."
  @spec of(Ecto.UUID.t()) :: [map()]
  def of(workload_id) do
    Repo.all(
      from s in InteractiveSession,
        where: s.workload_id == ^workload_id,
        order_by: [asc: s.started_at, asc: s.process],
        limit: @most,
        select: %{
          os_user: s.os_user,
          github_login: s.github_login,
          started_at: s.started_at,
          ended_at: s.ended_at,
          seconds: s.seconds,
          exit_code: s.exit_code,
          turns_by: s.turns_by,
          process: s.process
        }
    )
  end
end
