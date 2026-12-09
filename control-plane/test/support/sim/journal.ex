defmodule ControlPlane.Sim.Journal do
  @moduledoc """
  What the simulation did, written as it happened by every worker and by the world: each
  request a worker made and the status it got, each claim granted, each fault injected. It is
  the ground truth the audit compares the database with, because the database cannot say what
  a dead worker meant to do. Entries are kept in the order they were written.
  """

  @table :control_plane_sim_journal

  @doc "Make an empty journal. One simulation at a time owns it."
  def start do
    if :ets.whereis(@table) != :undefined, do: :ets.delete(@table)
    :ets.new(@table, [:named_table, :public, :ordered_set])
    :ok
  end

  def stop do
    if :ets.whereis(@table) != :undefined, do: :ets.delete(@table)
    :ok
  end

  @doc "Add an entry; `kind` says what sort it is."
  def add(kind, fields) when is_atom(kind) and is_map(fields) do
    :ets.insert(
      @table,
      {System.unique_integer([:monotonic, :positive]), Map.put(fields, :kind, kind)}
    )

    :ok
  end

  @doc "Every entry, oldest first, or only those of one kind."
  def all do
    @table |> :ets.tab2list() |> Enum.map(&elem(&1, 1))
  end

  def all(kind), do: Enum.filter(all(), &(&1.kind == kind))
end
