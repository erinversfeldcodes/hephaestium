defmodule ControlPlane.Dashboard do
  @moduledoc """
  Where a person reads what an agent wrote. Both repositories are public, so the ticket and the
  pull request carry a link to the run on the dashboard instead of the agent's words, and only
  when that link can be made: with no public address configured there is nowhere to point, so
  the words stay where they were and nothing is lost.
  """

  alias ControlPlane.Workload

  @doc "The dashboard's public address without a trailing slash, or nil when none is configured."
  @spec url() :: String.t() | nil
  def url do
    case Application.get_env(:control_plane, :dashboard, [])[:url] do
      url when is_binary(url) ->
        case String.trim(url) |> String.trim_trailing("/") do
          "" -> nil
          trimmed -> trimmed
        end

      _ ->
        nil
    end
  end

  @doc """
  What stopped a run, as one of a few fixed phrases: the executor's own reason can carry what an
  agent wrote and paths on the machine, so where the dashboard holds the words, a ticket or a
  pull request says only which kind of thing happened.
  """
  @spec reason_class(%Workload{}) :: String.t()
  def reason_class(%Workload{state: state, reason: reason}) do
    said = String.downcase(reason || "")

    cond do
      said =~ "gate" -> "a gate failed"
      said =~ "budget" -> "the budget was spent"
      said =~ "usage limit" -> "the usage limit was reached"
      said =~ "push" and said =~ "refused" -> "the push was refused"
      said =~ "pull request" and said =~ "open" -> "the pull request could not be opened"
      state == "timed_out" or said =~ "timed out" -> "the run timed out"
      state == "cancelled" or said =~ "cancel" -> "the run was cancelled"
      state == "failed" -> "the run failed"
      true -> "the run ended"
    end
  end

  @doc """
  What a run's ended-as is said as, where it is posted: the executor's own words when there is no
  dashboard to hold them, and a fixed phrase when there is.
  """
  @spec said_reason(%Workload{}) :: String.t()
  def said_reason(%Workload{reason: reason, state: state} = workload) do
    cond do
      url() -> reason_class(workload)
      reason in [nil, ""] -> state
      true -> reason
    end
  end

  @doc "The address of a ticket on the dashboard, or nil when there is none."
  @spec ticket_link(String.t(), integer()) :: String.t() | nil
  def ticket_link(repository, number) do
    if base = url(), do: "#{base}/tickets/#{repository}/#{number}"
  end

  @doc "The address of a run on its ticket's page, or nil when the dashboard's address is not configured."
  @spec run_link(%Workload{}) :: String.t() | nil
  def run_link(%Workload{} = workload) do
    case url() do
      nil ->
        nil

      base ->
        "#{base}/tickets/#{workload.repository}/#{workload.ticket_number}#run-#{workload.id}"
    end
  end
end
