defmodule ControlPlane.Sim.Rng do
  @moduledoc """
  The random choices of a simulation, as pure functions of the seed and a label that names the
  choice: the same seed and label always give the same answer, whatever order the processes
  that ask run in. A run therefore repeats its plan (which worker is given which fate, which
  calls to the code host fail) however its concurrent parts interleave.
  """

  @doc "An integer from 0 up to but not including `n`."
  @spec int(integer(), term(), pos_integer()) :: non_neg_integer()
  def int(seed, label, n), do: :erlang.phash2({seed, label}, n)

  @doc "Whether a choice named `label` comes up, `percent` times in a hundred."
  @spec chance?(integer(), term(), number()) :: boolean()
  def chance?(seed, label, percent), do: int(seed, label, 10_000) < percent * 100

  @doc "One of `weighted` (a list of `{value, weight}`), by a draw named `label`."
  @spec pick(integer(), term(), [{term(), pos_integer()}]) :: term()
  def pick(seed, label, weighted) do
    total = weighted |> Enum.map(&elem(&1, 1)) |> Enum.sum()

    {:found, value} =
      Enum.reduce_while(weighted, int(seed, label, total), fn {value, weight}, left ->
        if left < weight, do: {:halt, {:found, value}}, else: {:cont, left - weight}
      end)

    value
  end

  @doc "The list shuffled by a draw named `label`."
  @spec shuffle(integer(), term(), [term()]) :: [term()]
  def shuffle(seed, label, list) do
    list
    |> Enum.with_index()
    |> Enum.sort_by(fn {_, index} -> int(seed, {label, index}, 1_000_000_007) end)
    |> Enum.map(&elem(&1, 0))
  end
end
