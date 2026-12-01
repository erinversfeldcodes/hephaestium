defmodule ControlPlane.Backpressure do
  @moduledoc """
  Holding back while the database is struggling. When work meets a database that cannot be
  had in time, nothing new is taken on for a while: intake starts nothing and a claim is
  turned away. The while grows with each failure in a row and one success ends it, so that a
  database which has recovered is used at once and one which has not is asked less and less.

  Passes that finish work already taken on are not held back: they are what shows the
  database is well again, and they hold what is waiting on them.
  """

  use Agent

  require Logger

  # Long enough that a pool that timed out has drained before it is asked again, and short
  # enough that a blip costs less than a scheduled minute.
  @first_seconds 30
  # The hourly pass is the backstop for everything intake does, so waiting much less than
  # that loses nothing; ten minutes is six tries in an hour of trouble.
  @longest_seconds 600

  # What Postgres says when it is struggling, as opposed to refusing a statement.
  @struggling [
    :query_canceled,
    :too_many_connections,
    :admin_shutdown,
    :crash_shutdown,
    :cannot_connect_now,
    :lock_not_available
  ]

  def start_link(_opts), do: Agent.start_link(&clear/0, name: __MODULE__)

  # No time stands for "nothing is held back": the monotonic clock may be negative.
  defp clear, do: %{delay: 0, until: nil}

  @doc "Whether an error says the database is struggling."
  @spec database_trouble?(Exception.t()) :: boolean()
  def database_trouble?(%DBConnection.ConnectionError{}), do: true
  def database_trouble?(%Postgrex.Error{postgres: %{code: code}}), do: code in @struggling
  def database_trouble?(_), do: false

  @doc "Note an error. Only database trouble slows anything."
  @spec failed(Exception.t(), integer()) :: :ok
  def failed(error, now \\ now()) do
    if database_trouble?(error) do
      delay =
        Agent.get_and_update(__MODULE__, fn %{delay: delay} ->
          delay = min(max(delay * 2, @first_seconds), @longest_seconds)
          {delay, %{delay: delay, until: now + delay}}
        end)

      Logger.warning("the database is struggling; nothing new is taken on for #{delay} seconds")
    end

    :ok
  end

  @doc "Note that work got through: nothing is held back, and the delay starts again."
  @spec succeeded() :: :ok
  def succeeded, do: Agent.update(__MODULE__, fn _ -> clear() end)

  @doc "How many seconds nothing new is to be taken on for; zero when nothing is held back."
  @spec wait_seconds(integer()) :: non_neg_integer()
  def wait_seconds(now \\ now()) do
    case Agent.get(__MODULE__, & &1.until) do
      nil -> 0
      until -> max(until - now, 0)
    end
  end

  @doc "Do some work, noting database trouble it meets. The error still raises."
  @spec watch((-> result)) :: result when result: var
  def watch(work) do
    work.()
  rescue
    error ->
      failed(error)
      reraise error, __STACKTRACE__
  end

  defp now, do: System.monotonic_time(:second)
end
