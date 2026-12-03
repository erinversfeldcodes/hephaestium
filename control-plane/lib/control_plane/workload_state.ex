defmodule ControlPlane.WorkloadState do
  @moduledoc """
  The states a workload is in, grouped as the rest of the control plane asks about them: one that
  is under way, one that has ended badly, and one that is either under way or still waiting. A
  guard is for a `when`, and a function is for a query's `in`.
  """

  @running ~w(preparing running gating)
  @failed ~w(failed timed_out)
  @active ~w(queued) ++ @running

  @doc "Whether the state is one a run is under way in."
  defguard is_running(state) when state in @running

  @doc "Whether the state is one a run ended badly in."
  defguard is_failed(state) when state in @failed

  @doc "The states a run is under way in."
  @spec running() :: [String.t()]
  def running, do: @running

  @doc "The states a run ended badly in."
  @spec failed() :: [String.t()]
  def failed, do: @failed

  @doc "The states of a run that is waiting or under way."
  @spec active() :: [String.t()]
  def active, do: @active
end
