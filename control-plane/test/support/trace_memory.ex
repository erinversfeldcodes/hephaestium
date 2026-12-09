defmodule ControlPlane.Trace.Memory do
  @moduledoc """
  An exporter that keeps what it is given, for a test to read. It stands where the OTLP exporter
  stands, so a test shows what would be sent without a collector.
  """

  @behaviour ControlPlane.Trace.Exporter

  use Agent

  def start_link(_), do: Agent.start_link(fn -> [] end, name: __MODULE__)

  @impl true
  def export(spans, _endpoint) do
    Agent.update(__MODULE__, &(&1 ++ [spans]))
    :ok
  end

  @doc "Every batch exported so far, oldest first."
  def batches, do: Agent.get(__MODULE__, & &1)

  @doc "Every span exported so far."
  def spans, do: batches() |> List.flatten()
end
