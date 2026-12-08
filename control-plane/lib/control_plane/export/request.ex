defmodule ControlPlane.Export.Request do
  @moduledoc """
  What a request for a table of the record asks for: which table, in which format, over which
  range, how many rows, and from where to go on. A request that cannot be answered says why, in
  words for the person who made it.
  """

  alias ControlPlane.Api.Params
  alias ControlPlane.Clock

  @max_days 31
  @default_limit 1_000
  @max_limit 5_000

  @tables ~w(runs skills findings verdicts spend)

  @type t :: %{
          table: String.t(),
          format: :csv | :json,
          from: DateTime.t(),
          to: DateTime.t(),
          limit: pos_integer(),
          after: nil | {DateTime.t(), Ecto.UUID.t(), non_neg_integer()},
          agent_text: boolean()
        }

  @doc "The tables there are."
  @spec tables() :: [String.t()]
  def tables, do: @tables

  @doc "The most days one request may cover."
  @spec max_days() :: pos_integer()
  def max_days, do: @max_days

  @doc """
  What a request asks for, from its query parameters, or why it cannot be answered. The range
  is `days` ending now (one day when nothing is said), or `from` and `to` as dates with the last
  day included; it is at most #{@max_days} days.
  """
  @spec parse(map(), DateTime.t()) :: {:ok, t()} | {:error, String.t()}
  def parse(params, now \\ DateTime.utc_now()) do
    with {:ok, table} <-
           one_of(params["table"], @tables, "table is one of #{Enum.join(@tables, ", ")}"),
         {:ok, format} <- format(params["format"]),
         {:ok, {from, to}} <- range(params, now),
         {:ok, limit} <- limit(params["limit"]),
         {:ok, position} <- cursor(params["after"]),
         {:ok, agent_text} <- include(params["include"]) do
      {:ok,
       %{
         table: table,
         format: format,
         from: from,
         to: to,
         limit: limit,
         after: position,
         agent_text: agent_text
       }}
    end
  end

  defp one_of(value, allowed, message) do
    if value in allowed, do: {:ok, value}, else: {:error, message}
  end

  defp format(nil), do: {:ok, :csv}

  defp format("csv"), do: {:ok, :csv}

  defp format("json"), do: {:ok, :json}

  defp format(_), do: {:error, "format is csv or json"}

  defp include(nil), do: {:ok, false}

  defp include("agent_text"), do: {:ok, true}

  defp include(_), do: {:error, "include is agent_text, or left out"}

  defp limit(nil), do: {:ok, @default_limit}

  defp limit(text) do
    case Params.integer(to_string(text), 1..@max_limit) do
      {:ok, number} -> {:ok, number}
      :error -> {:error, "limit is a whole number from 1 to #{@max_limit}"}
    end
  end

  defp range(%{"from" => _} = params, now), do: dated(params, now)

  defp range(%{"to" => _} = params, now), do: dated(params, now)

  defp range(params, now) do
    case params["days"] do
      nil -> {:ok, {Clock.days_ago(now, 1), now}}
      text -> days(text, now)
    end
  end

  defp days(text, now) do
    case Params.integer(to_string(text), 1..@max_days) do
      {:ok, days} -> {:ok, {Clock.days_ago(now, days), now}}
      :error -> {:error, "days is a whole number from 1 to #{@max_days}"}
    end
  end

  defp dated(params, now) do
    today = DateTime.to_date(now)

    with {:ok, last} <- date(params["to"], today),
         {:ok, first} <- date(params["from"], last) do
      cond do
        Date.compare(first, last) == :gt ->
          {:error, "from is not after to"}

        Date.diff(last, first) + 1 > @max_days ->
          {:error, "the range is at most #{@max_days} days"}

        true ->
          {:ok, {midnight(first), midnight(Date.add(last, 1))}}
      end
    end
  end

  defp date(nil, default), do: {:ok, default}

  defp date(text, _default) do
    case Date.from_iso8601(to_string(text)) do
      {:ok, date} -> {:ok, date}
      _ -> {:error, "from and to are dates, as 2026-12-01"}
    end
  end

  defp midnight(date), do: DateTime.new!(date, ~T[00:00:00.000000], "Etc/UTC")

  defp cursor(nil), do: {:ok, nil}

  defp cursor(text) do
    with {:ok, decoded} <- Base.url_decode64(to_string(text), padding: false),
         [at, id, n] <- String.split(decoded, "|"),
         {:ok, at, 0} <- DateTime.from_iso8601(at),
         {:ok, id} <- Ecto.UUID.cast(id),
         {n, ""} when n >= 0 <- Integer.parse(n) do
      {:ok, {at, id, n}}
    else
      _ -> {:error, "after is a cursor this export gave"}
    end
  end

  @doc "A position in a table as the cursor a caller gives back to go on from it."
  @spec encode({DateTime.t(), Ecto.UUID.t(), non_neg_integer()}) :: String.t()
  def encode({at, id, n}),
    do: Base.url_encode64("#{DateTime.to_iso8601(at)}|#{id}|#{n}", padding: false)
end
