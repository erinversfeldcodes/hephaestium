defmodule ControlPlane.Backpressure do
  @moduledoc """
  Holding back while the database is struggling. When work meets a database that cannot be
  had in time, nothing new is taken on for a while: intake starts nothing and a claim is
  turned away. The while grows when work fails again after a while has run out, and one
  success ends it, so that a database which has recovered is used at once and one which has
  not is asked less and less. Failures that arrive together are one failure.

  Passes that finish work already taken on are not held back: they are what shows the
  database is well again, and they hold what is waiting on them.
  """

  use Agent

  require Logger

  # The first wait is set from a measurement: the production database's compute started in 0.36
  # to 2.4 seconds (Neon's operations of 23 to 25 November 2026), so ten seconds is about four
  # times the slowest start seen, and a blip delays work by no more than that. The longest is
  # not measured, because no outage of the database has been timed yet, since what would time
  # it is kept in that database; it is set by what it costs: work waits at most ten minutes
  # after a database has recovered, unless a settle pass succeeds sooner, and a database that
  # is still down is asked six times an hour. Each hold now logs how long it lasted when it
  # ends, so that it can be set from outages that really happened.
  @first_seconds 10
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
  defp clear, do: %{delay: 0, until: nil, began: nil, waits: 0}

  @doc "Whether an error says the database is struggling."
  @spec database_trouble?(Exception.t()) :: boolean()
  def database_trouble?(%DBConnection.ConnectionError{}), do: true
  def database_trouble?(%Postgrex.Error{postgres: %{code: code}}), do: code in @struggling
  def database_trouble?(_), do: false

  @doc "Note an error. Only database trouble slows anything."
  @spec failed(Exception.t(), integer()) :: :ok
  def failed(error, now \\ now()) do
    if database_trouble?(error) do
      message = Exception.message(error)

      case Agent.get_and_update(__MODULE__, &held(&1, message, now)) do
        nil ->
          :ok

        delay ->
          Logger.warning(
            "the database is struggling; nothing new is taken on for #{delay} seconds"
          )
      end
    end

    :ok
  end

  # What a failure does to what is held: nothing when it arrives inside a wait, since it is more of
  # the failure that began it, and otherwise a wait twice as long as the last, within the bounds.
  # The first failure of a run of them is how the trouble began.
  defp held(%{until: until} = state, _message, now) when is_integer(until) and now < until,
    do: {nil, state}

  defp held(state, message, now) do
    delay = min(max(state.delay * 2, @first_seconds), @longest_seconds)

    {delay,
     %{
       delay: delay,
       until: now + delay,
       began: state.began || {now, message},
       waits: state.waits + 1
     }}
  end

  @doc """
  Note that work got through: nothing is held back, and the delay starts again. A hold that
  ends says how long the database struggled and what began it, which is what the waits are to
  be set from.
  """
  @spec succeeded(integer()) :: :ok
  def succeeded(now \\ now()) do
    ended = Agent.get_and_update(__MODULE__, fn state -> {state, clear()} end)

    case ended do
      %{began: {at, reason}, waits: waits} ->
        Logger.warning(
          "the database struggled for #{max(now - at, 0)} seconds (#{waits} #{if waits == 1, do: "wait", else: "waits"}), and is well again; it began with: #{String.slice(reason, 0, 200)}"
        )

      _ ->
        :ok
    end
  end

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
