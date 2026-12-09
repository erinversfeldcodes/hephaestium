defmodule ControlPlane.Api.Read.Events do
  @moduledoc """
  A workload's events in order, a page at a time, and what the agent said.
  """

  import Ecto.Query

  alias ControlPlane.{
    Account,
    Diagnoses,
    Event,
    Repo,
    Workload
  }

  @max_page 500

  @doc "The largest page of events one request may ask for."
  def max_page, do: @max_page

  @doc """
  A page of a workload's events after a sequence number, in order, with the cursor to ask for
  the next page (`nil` when this one was not full).
  """
  @spec events(Ecto.UUID.t(), non_neg_integer(), pos_integer()) :: %{
          events: [map()],
          next: integer() | nil
        }
  def events(workload_id, after_sequence, limit) do
    events = events_after(workload_id, after_sequence, limit)

    next = if length(events) == limit, do: List.last(events).sequence

    %{events: Enum.map(events, &event/1), next: next}
  end

  @doc "The events after a sequence number, up to a limit, as the schema rows."
  @spec events_after(Ecto.UUID.t(), non_neg_integer(), pos_integer()) :: [%Event{}]
  def events_after(workload_id, after_sequence, limit) do
    Repo.all(
      from e in Event,
        where: e.workload_id == ^workload_id and e.sequence > ^after_sequence,
        order_by: e.sequence,
        limit: ^limit
    )
  end

  @doc "An event as the API writes it."
  @spec event(%Event{}) :: map()
  def event(%Event{} = e),
    do: %{sequence: e.sequence, time: e.time, kind: e.kind, event: e.event}

  @doc """
  What an agent wrote in a run, which is read only behind the login: its last message as its
  account; for a run that stopped to ask, its question; for a run that was diagnosed, what
  stopped it; and for a revision, what it says of each finding. All are cleaned of terminal
  escapes and are otherwise what the executor sent, whose redaction of the secrets it holds has
  already been applied. The first three are nil, and the findings empty, when there is none.
  """
  @spec agent_text(%Workload{}) :: map()
  def agent_text(%Workload{} = w) do
    record = w.record || %{}

    %{
      workload: w.id,
      account: Account.last_message(w.id),
      question: written(record["question"]),
      diagnosis: written(Diagnoses.said(w)),
      findings: Enum.map(List.wrap(record["findingAccounts"]), &finding/1)
    }
  end

  defp finding(account) do
    Map.new(~w(finding changed evidence cannot)a, fn field ->
      {field, written(account[Atom.to_string(field)]) || ""}
    end)
  end

  defp written(text) when is_binary(text) and text != "",
    do: text |> Account.clean() |> String.trim()

  defp written(_), do: nil
end
