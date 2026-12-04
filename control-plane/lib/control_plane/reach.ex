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
  # A judgement of a ticket may be given the observations, to settle what it owes as seen after a
  # deploy; it reads, as an agent does, and has neither subagents nor search.
  @observes @changes ++ ["completeness"]

  @doc "Put what was switched on for the repository in the workload, when anything was."
  @spec add(map(), String.t()) :: map()
  def add(workload, repository) do
    settings = Application.get_env(:control_plane, :reach) || []
    kind = WorkloadKind.of(workload)
    changes? = kind in @changes

    subagents = changes? and repository in List.wrap(settings[:subagents])
    search = changes? and repository in List.wrap(settings[:search])

    observe =
      if kind in @observes, do: Map.get(settings[:observe] || %{}, repository, []), else: []

    if subagents or search or observe != [] do
      reach = %{
        "subagents" => subagents,
        "search" => search,
        "fetchDomains" => if(search, do: List.wrap(settings[:fetch_domains]), else: [])
      }

      Map.put(
        workload,
        "reach",
        if(observe == [], do: reach, else: Map.put(reach, "observe", observe))
      )
    else
      workload
    end
  end
end
