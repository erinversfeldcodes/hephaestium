defmodule ControlPlane.Stats do
  @moduledoc """
  The arithmetic the figures are made of: a share, a mean, a median. Each answers `nil` where
  there is nothing to measure, never zero, so that a figure of nothing is not read as a figure of
  none. None of them rounds; a caller whose answer is part of what a person reads rounds it with
  `round_to/2`, to the places that answer is given in.
  """

  @doc "How much of `whole` is `part`, or `nil` where there is no whole."
  @spec ratio(number(), number()) :: float() | nil
  def ratio(_part, whole) when whole == 0, do: nil
  def ratio(part, whole), do: part / whole

  @doc "The mean of the values, or `nil` where there are none."
  @spec mean([number()]) :: float() | nil
  def mean([]), do: nil
  def mean(values), do: Enum.sum(values) / length(values)

  @doc "The middle value, or the mean of the two middle ones, or `nil` where there are none."
  @spec median([number()]) :: float() | nil
  def median([]), do: nil

  def median(values) do
    sorted = Enum.sort(values)
    middle = div(length(sorted), 2)

    if rem(length(sorted), 2) == 1,
      do: Enum.at(sorted, middle) * 1.0,
      else: (Enum.at(sorted, middle - 1) + Enum.at(sorted, middle)) / 2
  end

  @doc "A figure to `places` decimal places, `nil` staying `nil`."
  @spec round_to(number() | nil, 0..15) :: float() | nil
  def round_to(nil, _places), do: nil
  def round_to(value, places), do: Float.round(value * 1.0, places)
end
