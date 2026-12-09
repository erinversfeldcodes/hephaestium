defmodule ControlPlane.Trace.Attrs do
  @moduledoc """
  What the spans of a trace are built from: an attribute that is kept only where it says
  something, and a time the record wrote as text.
  """

  @doc "Add the attribute, unless its value is nothing, empty text or an empty list."
  @spec put_present(map(), term(), term()) :: map()
  def put_present(attributes, _key, nil), do: attributes
  def put_present(attributes, _key, ""), do: attributes
  def put_present(attributes, _key, []), do: attributes
  def put_present(attributes, key, value), do: Map.put(attributes, key, value)

  @doc "A time the record wrote as ISO 8601 text, or nothing where it is not one."
  @spec time(term()) :: DateTime.t() | nil
  def time(text) when is_binary(text) do
    case DateTime.from_iso8601(text) do
      {:ok, time, _} -> time
      _ -> nil
    end
  end

  def time(_), do: nil
end
