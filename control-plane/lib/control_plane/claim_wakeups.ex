defmodule ControlPlane.ClaimWakeups do
  @moduledoc """
  Tells the claims that are waiting for work that there is some, so that work on a pull
  request is taken as it appears and not at a waiting claim's next look. A waiting claim looks
  again anyway after a while, so a wake that is missed costs only that while.
  """

  @registry __MODULE__

  def child_spec(_), do: Registry.child_spec(keys: :duplicate, name: @registry)

  @doc "Have this process told, until it ends."
  @spec register() :: :ok
  def register do
    {:ok, _} = Registry.register(@registry, :claim, nil)
    :ok
  end

  @doc "Wait to be told, for at most `milliseconds`: `:woken` when it was, `:timeout` when not."
  @spec wait(non_neg_integer()) :: :woken | :timeout
  def wait(milliseconds) do
    receive do
      {__MODULE__, :work} -> :woken
    after
      milliseconds -> :timeout
    end
  end

  @doc "Tell every waiting claim."
  @spec notify() :: :ok
  def notify,
    do:
      Registry.dispatch(@registry, :claim, fn waiting ->
        for {pid, _} <- waiting, do: send(pid, {__MODULE__, :work})
      end)
end
