defmodule ControlPlane.Text do
  @moduledoc """
  The small things the words of a sentence are made of: text a record left empty, and a noun that
  agrees with the number it counts.
  """

  @doc "The text, or nothing where it is empty."
  @spec blank(String.t() | nil) :: String.t() | nil
  def blank(""), do: nil
  def blank(text), do: text

  @doc "The noun, in the plural unless there is exactly one."
  @spec plural(integer(), String.t()) :: String.t()
  def plural(1, noun), do: noun
  def plural(_number, noun), do: noun <> "s"

  @doc "One word or the other, for a sentence whose plural is not the noun and an s."
  @spec plural(integer(), String.t(), String.t()) :: String.t()
  def plural(1, one, _many), do: one
  def plural(_number, _one, many), do: many

  @doc "The number and its noun: `1 ticket`, `2 tickets`."
  @spec count(integer(), String.t()) :: String.t()
  def count(1, noun), do: "1 #{noun}"
  def count(number, noun), do: "#{number} #{noun}s"
end
