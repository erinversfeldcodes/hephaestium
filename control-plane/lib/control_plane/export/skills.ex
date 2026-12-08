defmodule ControlPlane.Export.Skills do
  @moduledoc """
  The table of skills: one row for each skill a run loaded or was given.
  """

  alias ControlPlane.{Text, Workload}
  alias ControlPlane.Export.Row

  @columns Row.key_columns() ++ [:skill, :sha256, :use]

  @doc "The columns of the table, in order."
  @spec columns() :: [atom()]
  def columns, do: @columns

  @doc "The columns added when the agent's own text is asked for."
  @spec agent_columns() :: [atom()]
  def agent_columns, do: []

  @parts [workload: ["ticket"], present: [], record: ["skills"]]

  @doc "The parts of a workload's two documents the table reads: the documents are large."
  @spec parts() :: keyword()
  def parts, do: @parts

  @doc "The rows a workload gives: one for each skill it loaded."
  @spec rows(%Workload{}, boolean()) :: [map()]
  def rows(%Workload{} = w, _agent_text), do: skills(w)

  defp skills(%Workload{record: %{"skills" => skills}} = w) when is_list(skills) do
    for %{"name" => name} = skill <- skills do
      Map.merge(Row.keys(w), %{
        skill: name,
        sha256: Text.blank(skill["sha256"]),
        use:
          skill["use"]
          |> to_string()
          |> String.replace_prefix("USE_", "")
          |> String.downcase()
          |> Text.blank()
      })
    end
  end

  defp skills(_), do: []
end
