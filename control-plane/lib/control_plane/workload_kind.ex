defmodule ControlPlane.WorkloadKind do
  @moduledoc """
  What a workload is for, told by the field of its request that asks for it. A request with
  none of them is an implementation.
  """

  @kinds ~w(revision review completeness gap)

  @doc "The fields that name a kind."
  @spec fields() :: [String.t()]
  def fields, do: @kinds

  @doc "The kind of a request."
  @spec of(map() | nil) :: String.t()
  def of(request) do
    request = request || %{}
    Enum.find(@kinds, "implementation", &Map.has_key?(request, &1))
  end
end
