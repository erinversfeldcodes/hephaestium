defmodule ControlPlane.Export.Csv do
  @moduledoc """
  A page of a table as CSV, written so that what an agent wrote cannot run as a formula when a
  person opens the file.
  """

  @doc "A page as CSV: one header row, then a row for each, ended by a CRLF as the format has it."
  @spec render(map()) :: iodata()
  def render(%{columns: columns, rows: rows}) do
    [line(Enum.map(columns, &Atom.to_string/1))] ++
      for row <- rows, do: line(Enum.map(columns, &cell(Map.get(row, &1))))
  end

  defp line(cells), do: [Enum.intersperse(Enum.map(cells, &quote_cell/1), ","), "\r\n"]

  defp cell(nil), do: ""

  defp cell(list) when is_list(list), do: Enum.map_join(list, ";", &cell/1)

  defp cell(%DateTime{} = at), do: DateTime.to_iso8601(at)

  defp cell(value) when is_binary(value), do: value

  defp cell(value), do: to_string(value)

  # A cell that a spreadsheet would read as a formula is written with a leading apostrophe, so
  # that text an agent wrote cannot run when a person opens the file.
  defp quote_cell(<<first, _::binary>> = text) when first in [?=, ?+, ?-, ?@, ?\t, ?\r] do
    if text =~ ~r/\A-?[0-9]+(\.[0-9]+)?\z/, do: text, else: quote_cell("'" <> text)
  end

  defp quote_cell(text) do
    if String.contains?(text, [",", "\"", "\n", "\r"]),
      do: ["\"", String.replace(text, "\"", "\"\""), "\""],
      else: text
  end
end
