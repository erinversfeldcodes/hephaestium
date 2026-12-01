defmodule ControlPlane.Cut do
  @moduledoc """
  A text held to a number of bytes, from whichever end matters, without splitting a character.
  """

  @doc "The first `bytes` of the text, at most."
  @spec first(String.t(), non_neg_integer()) :: String.t()
  def first(text, bytes) when byte_size(text) <= bytes, do: text
  def first(text, bytes), do: text |> binary_part(0, bytes) |> without_partial_end(3)

  @doc "The last `bytes` of the text, at most."
  @spec last(String.t(), non_neg_integer()) :: String.t()
  def last(text, bytes) when byte_size(text) <= bytes, do: text

  def last(text, bytes),
    do: text |> binary_part(byte_size(text) - bytes, bytes) |> without_partial_start()

  # A character is at most four bytes, so at most three of a split one are left. A text that
  # was not UTF-8 to begin with keeps the rest as it is.
  defp without_partial_end(chunk, tries) do
    if tries == 0 or chunk == "" or String.valid?(chunk),
      do: chunk,
      else: without_partial_end(binary_part(chunk, 0, byte_size(chunk) - 1), tries - 1)
  end

  # The bytes that only continue a character say they do.
  defp without_partial_start(<<byte, rest::binary>>) when byte in 0x80..0xBF,
    do: without_partial_start(rest)

  defp without_partial_start(chunk), do: chunk
end
