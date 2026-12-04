defmodule ControlPlane.Reach do
  @moduledoc """
  What a run's agent may reach beyond its workspace, which is nothing unless a person switched it
  on for the repository (ADR 0047): subagents, a search of the web for documentation, and the hosts
  a page may be fetched from. The workload says what was switched on, so the executor needs no
  setting of its own, and a workload that was switched nothing on for says nothing.

  Only a run that changes code is given it. A review, a judgement or a step that reads has the
  tools it has.
  """

  alias ControlPlane.WorkloadKind

  @changes ["implementation", "revision"]

  @doc "Put what was switched on for the repository in the workload, when anything was."
  @spec add(map(), String.t()) :: map()
  def add(workload, repository) do
    settings = Application.get_env(:control_plane, :reach) || []

    if WorkloadKind.of(workload) in @changes do
      subagents = repository in List.wrap(settings[:subagents])
      search = repository in List.wrap(settings[:search])

      if subagents or search do
        Map.put(workload, "reach", %{
          "subagents" => subagents,
          "search" => search,
          "fetchDomains" => if(search, do: List.wrap(settings[:fetch_domains]), else: [])
        })
      else
        workload
      end
    else
      workload
    end
  end
end
