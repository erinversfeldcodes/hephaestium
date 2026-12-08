defmodule ControlPlane.Api.Params do
  @moduledoc """
  Reading what a request asks for. A parameter that is not what it should be is an error the
  caller answers with a 400 or a 404; it is never an exception, and it is never guessed at.
  """

  import Plug.Conn, only: [fetch_query_params: 1]

  @doc "A whole number written in digits, in `range`; a number out of range or not a number is `:error`."
  @spec integer(term(), Range.t()) :: {:ok, integer()} | :error
  def integer(value, range) when is_binary(value) do
    case Integer.parse(value) do
      {number, ""} -> if number in range, do: {:ok, number}, else: :error
      _ -> :error
    end
  end

  def integer(_value, _range), do: :error

  @doc "The query parameter `name` as a whole number in `range`, or `default` where it is not given."
  @spec query_integer(Plug.Conn.t(), String.t(), integer(), Range.t()) ::
          {:ok, integer()} | :error
  def query_integer(conn, name, default, range) do
    case fetch_query_params(conn).query_params[name] do
      nil -> {:ok, default}
      value -> integer(value, range)
    end
  end

  @doc "The query parameter `name` where it is given as some text, and nothing where it is not or is empty."
  @spec query_text(Plug.Conn.t(), String.t()) :: String.t() | nil
  def query_text(conn, name) do
    case fetch_query_params(conn).query_params[name] do
      text when is_binary(text) and text != "" -> text
      _ -> nil
    end
  end

  @doc "`value` where it is one of `allowed`, and `:error` where it is not."
  @spec one_of(term(), [term()]) :: {:ok, term()} | :error
  def one_of(value, allowed), do: if(value in allowed, do: {:ok, value}, else: :error)
end
