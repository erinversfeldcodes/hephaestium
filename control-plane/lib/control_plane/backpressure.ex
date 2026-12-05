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

  # The first wait is about four times the slowest start of the database's compute that was seen
  # (0.36 to 2.4 seconds), so a blip delays work by no more than that. The longest is not
  # measured: it is what it costs, work waiting at most ten minutes after the database has
  # recovered and a database still down being asked six times an hour. Each hold logs how long it
  # lasted when it ends, so that the longest can be set from outages that really happened.
  @first_seconds 10
  @longest_seconds 600

  # What Postgres says when it is struggling, as opposed to refusing a statement.
  @struggling [
    :query_canceled,
    :too_many_connections,
    :admin_shutdown,
    :crash_shutdown,
    :cannot_connect_now,
    :lock_not_available,
    # Neon's refusal for a project over its quota (SQLSTATE 53000, HTTP 402 on its API).
    :insufficient_resources
  ]

  # How long a refusal for the quota is remembered. It outlives the outage on purpose: while the
  # database refuses everything nothing can be written, so a person can be told only once it
  # answers again.
  @quota_memory_seconds 6 * 3600

  def start_link(_opts), do: Agent.start_link(&clear/0, name: __MODULE__)

  # No time stands for "nothing is held back": the monotonic clock may be negative.
  defp clear, do: %{delay: 0, until: nil, began: nil, waits: 0, quota_at: nil}

  @doc "Whether an error says the database is struggling."
  @spec database_trouble?(Exception.t()) :: boolean()
  def database_trouble?(%DBConnection.ConnectionError{}), do: true
  def database_trouble?(%Postgrex.Error{postgres: %{code: code}}), do: code in @struggling
  def database_trouble?(_), do: false

  @doc """
  Whether an error says the database's account or project is over its quota: Postgres's
  `insufficient_resources`, or the words Neon uses for it. The words are from the refusal of
  2026-11-25 as it was reported; the code is Neon's documented one and has not been seen here.
  """
  @spec quota_refused?(Exception.t()) :: boolean()
  def quota_refused?(%Postgrex.Error{postgres: %{code: :insufficient_resources}}), do: true

  def quota_refused?(%Postgrex.Error{postgres: %{message: message}}) when is_binary(message),
    do: message =~ ~r/exceeded the .*quota/i

  def quota_refused?(%DBConnection.ConnectionError{message: message}) when is_binary(message),
    do: message =~ ~r/exceeded the .*quota/i

  def quota_refused?(_), do: false

  @doc "When the database last refused for its quota, if that was lately enough to be remembered."
  @spec quota_refused_at(DateTime.t()) :: DateTime.t() | nil
  def quota_refused_at(now \\ DateTime.utc_now()) do
    case Agent.get(__MODULE__, & &1.quota_at) do
      %DateTime{} = at ->
        if DateTime.diff(now, at, :second) <= @quota_memory_seconds, do: at

      _ ->
        nil
    end
  end

  @doc "Forget a remembered refusal for the quota."
  @spec forget_quota() :: :ok
  def forget_quota, do: Agent.update(__MODULE__, &%{&1 | quota_at: nil})

  @doc "Note an error. Only database trouble slows anything."
  @spec failed(Exception.t(), integer()) :: :ok
  def failed(error, now \\ now()) do
    if quota_refused?(error),
      do: Agent.update(__MODULE__, &%{&1 | quota_at: DateTime.utc_now()})

    if database_trouble?(error) or quota_refused?(error) do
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
       state
       | delay: delay,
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
    ended =
      Agent.get_and_update(__MODULE__, fn state ->
        {state, %{clear() | quota_at: state.quota_at}}
      end)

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
