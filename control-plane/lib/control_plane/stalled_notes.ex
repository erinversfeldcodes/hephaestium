defmodule ControlPlane.StalledNotes do
  @moduledoc """
  Tell a person on the ticket that it is stalled, once, and that it is moving again when
  something happens. The finding is read as the board reads it (`ControlPlane.Stalled`); a pass
  that finds the same finding again says nothing, and a ticket that stalls again after moving is
  told again, since its last activity is a different time.

  A note that could not be written is taken back, so the next pass makes it. A clearing is told
  for a note whose ticket is no longer stalled from the time the note named.
  """

  import Ecto.Query

  require Logger

  alias ControlPlane.Api.Read.Tickets, as: Board
  alias ControlPlane.{Repo, StalledNote, Tracker}

  # The tickets of the board's first page: those active lately, which is where a ticket that
  # stalled is.
  @scanned 500

  @doc "One pass: how many tickets were told stalled and how many were told moving again."
  @spec run(DateTime.t()) :: %{noted: non_neg_integer(), cleared: non_neg_integer()}
  def run(now \\ DateTime.utc_now()) do
    rows = Board.tickets(@scanned, 0)
    found = for %{stalled: %{} = finding} = row <- rows, do: {row, finding}
    seen = MapSet.new(rows, &{&1.repository, &1.number})

    current =
      Map.new(found, fn {row, finding} -> {{row.repository, row.number}, finding.since} end)

    %{noted: Enum.count(found, &note(&1, now)), cleared: clear(seen, current, now)}
  end

  defp note({row, finding}, now) do
    {count, _} =
      Repo.insert_all(
        StalledNote,
        [
          %{
            repository: row.repository,
            ticket_number: row.number,
            idle_since: finding.since,
            noted_at: now
          }
        ],
        on_conflict: :nothing
      )

    count == 1 and told(row, finding)
  end

  defp told(row, finding) do
    case Tracker.comment_on_ticket(row.repository, row.number, noted_text(finding)) do
      :ok ->
        true

      {:error, message} ->
        Logger.warning(
          "could not say that #{row.repository}##{row.number} is stalled: #{message}"
        )

        Repo.delete_all(
          from n in StalledNote,
            where:
              n.repository == ^row.repository and n.ticket_number == ^row.number and
                n.idle_since == ^finding.since
        )

        false
    end
  end

  # A note is cleared when its ticket was read this pass and is not stalled from the time the
  # note named.
  defp clear(seen, current, now) do
    Repo.all(from n in StalledNote, where: is_nil(n.cleared_at))
    |> Enum.filter(fn note ->
      key = {note.repository, note.ticket_number}
      MapSet.member?(seen, key) and not same_since?(current[key], note.idle_since)
    end)
    |> Enum.count(&cleared(&1, now))
  end

  defp same_since?(%DateTime{} = since, idle_since),
    do: DateTime.compare(since, idle_since) == :eq

  defp same_since?(_, _), do: false

  defp cleared(note, now) do
    where =
      dynamic(
        [n],
        n.repository == ^note.repository and n.ticket_number == ^note.ticket_number and
          n.idle_since == ^note.idle_since
      )

    {1, _} = Repo.update_all(from(n in StalledNote, where: ^where), set: [cleared_at: now])

    case Tracker.comment_on_ticket(note.repository, note.ticket_number, cleared_text(note)) do
      :ok ->
        true

      {:error, message} ->
        Logger.warning(
          "could not say that #{note.repository}##{note.ticket_number} is moving again: #{message}"
        )

        Repo.update_all(from(n in StalledNote, where: ^where), set: [cleared_at: nil])
        false
    end
  end

  defp noted_text(finding) do
    "**Hephaestium:** nothing has happened on this ticket since #{DateTime.to_iso8601(finding.since)}, and it is stalled: #{finding.text}. " <>
      "This is said once; a note says when it is moving again."
  end

  defp cleared_text(note) do
    "**Hephaestium:** this ticket is moving again: something happened after it stalled (nothing had since #{DateTime.to_iso8601(note.idle_since)})."
  end
end
