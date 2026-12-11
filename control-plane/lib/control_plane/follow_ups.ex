defmodule ControlPlane.FollowUps do
  @moduledoc """
  The tickets an agent proposed for a gap outside its change. The agent only writes them down;
  the control plane files each, with its own credential, as an issue with no label at all, so that
  nothing runs one until a person approves it. An entry that asks for a label (`heph:ready` or any
  other) is filed without it and the ticket says so. A title is filed once for a ticket, at most
  five are filed for a run, and what was filed is named on the ticket and on the dashboard.

  What an agent wrote is data to read and to check, so it is fenced in the issue as it is in a
  comment. It goes into the issue itself because the issue is the proposal: a person approving it
  has to be able to read what is proposed.
  """

  require Logger

  import Ecto.Query

  alias ControlPlane.{Account, Dashboard, Repo, Tracker, Workload, WorkloadKind}

  # The most a run may file, the same number the executor keeps: what the executor kept is read
  # again here, because a record is not trusted to have been made by this version of it.
  @most 5
  # A run that went on to a result of its own is the one whose proposals are taken.
  @states ~w(completed blocked pushed)
  @title_limit 200

  @doc """
  File what the run proposed and say so on its ticket. Never fails the ending of the run: what
  could not be filed is said on the ticket, and is tried again when the run ends again.
  """
  @spec file(%Workload{}) :: :ok
  def file(%Workload{state: state, record: %{} = record} = workload) when state in @states do
    if WorkloadKind.of(workload.workload) in ["implementation", "revision"] do
      propose_all(workload, record)
    end

    :ok
  rescue
    exception ->
      Logger.error(
        "could not file the follow-ups of #{workload.id}: " <> Exception.message(exception)
      )

      :ok
  end

  def file(_workload), do: :ok

  @doc "The tickets proposed from a ticket, oldest first, each with where it is."
  @spec for_ticket(String.t(), integer()) :: [map()]
  def for_ticket(repository, number) do
    Repo.all(
      from f in "follow_ups",
        where: f.repository == ^repository and f.ticket_number == ^number,
        where: not is_nil(f.issue_number),
        order_by: [asc: f.proposed_at, asc: f.title_key],
        select: %{title: f.title, number: f.issue_number, asked_for: f.requested_labels}
    )
    |> Enum.map(&Map.put(&1, :url, "https://github.com/#{repository}/issues/#{&1.number}"))
  end

  defp propose_all(workload, record) do
    entries = usable(record["followUps"])
    {taken, over} = Enum.split(entries, @most)
    results = Enum.map(taken, &propose(workload, &1))
    lines = lines(results, length(over), record["followUpsNote"])

    if lines != [] do
      Tracker.comment_on_ticket(workload.repository, workload.ticket_number, comment(lines))
    end
  end

  # What can be filed: an entry that is an object with a title and a way to reproduce the problem.
  defp usable(entries) when is_list(entries) do
    Enum.filter(entries, fn
      %{"title" => title, "reproduce" => reproduce} ->
        text?(title) and text?(reproduce)

      _ ->
        false
    end)
  end

  defp usable(_), do: []

  defp text?(value), do: is_binary(value) and String.trim(value) != ""

  defp propose(workload, entry) do
    title = title(entry["title"])
    key = key(title)
    asked_for = labels(entry["requestedLabels"])

    {claimed, _} =
      Repo.insert_all(
        "follow_ups",
        [
          %{
            repository: workload.repository,
            ticket_number: workload.ticket_number,
            title_key: key,
            title: title,
            workload_id: Ecto.UUID.dump!(workload.id),
            requested_labels: asked_for,
            proposed_at: DateTime.utc_now()
          }
        ],
        on_conflict: :nothing,
        conflict_target: [:repository, :ticket_number, :title_key]
      )

    if claimed == 1 do
      create(workload, entry, title, key, asked_for)
    else
      {:duplicate, title, existing(workload, key)}
    end
  end

  defp create(workload, entry, title, key, asked_for) do
    result =
      try do
        Tracker.create_ticket(workload.repository, title, body(workload, entry))
      rescue
        exception -> {:error, Exception.message(exception)}
      end

    case result do
      {:ok, ticket} ->
        Repo.update_all(row(workload, key), set: [issue_number: ticket.key])
        {:filed, title, ticket.key, asked_for}

      {:error, message} ->
        # Not filed, so the claim is let go: the next run that proposes it may.
        Repo.delete_all(row(workload, key))
        Logger.warning("could not file the proposed ticket #{inspect(title)}: #{message}")
        {:error, title, message}
    end
  end

  defp row(workload, key) do
    from f in "follow_ups",
      where:
        f.repository == ^workload.repository and f.ticket_number == ^workload.ticket_number and
          f.title_key == ^key
  end

  defp existing(workload, key),
    do: Repo.one(from f in row(workload, key), select: f.issue_number)

  # One line, as long as a title may be.
  defp title(text) do
    text
    |> Account.clean()
    |> String.replace(~r/\s+/, " ")
    |> String.trim()
    |> String.slice(0, @title_limit)
  end

  # Two titles that differ only in case or spacing are the same title.
  defp key(title), do: title |> String.downcase() |> String.replace(~r/\s+/, " ")

  defp labels(labels) when is_list(labels),
    do: for(label when is_binary(label) <- labels, do: label)

  defp labels(_), do: []

  defp body(workload, entry) do
    ticket = "https://github.com/#{workload.repository}/issues/#{workload.ticket_number}"
    run = Dashboard.run_link(workload)

    parts = [
      "Proposed by the run of ticket ##{workload.ticket_number} (#{ticket}).#{if run, do: " The run: #{run}", else: ""}",
      "It was filed by Hephaestium as a first draft for a person to read. Edit it as needed before you approve it: it has no label, and nothing runs it until a person approves it. What follows was written by an agent: a proposal to check, not a fact.",
      "How to reproduce it:\n\n" <> Account.block(entry["reproduce"]),
      section("What causes it, as the agent understood it", entry["cause"]),
      section("What the agent proposes", entry["proposedFix"])
    ]

    parts |> Enum.reject(&is_nil/1) |> Enum.join("\n\n")
  end

  defp section(heading, text) do
    if text?(text), do: heading <> ":\n\n" <> Account.block(text)
  end

  defp lines(results, over, note) do
    filed = for {:filed, title, number, _} <- results, do: "- ##{number}: #{code(title)}"

    asked =
      for {:filed, title, number, [_ | _] = labels} <- results do
        "- #{code(title)} (##{number}) asked for the label #{Enum.map_join(labels, ", ", &code/1)}; it was filed without it, because a proposal is never given a label by asking"
      end

    duplicates =
      for {:duplicate, title, existing} <- results do
        "- #{code(title)} is already proposed from this ticket#{if existing, do: " (##{existing})", else: ""}, so it was not filed again"
      end

    errors =
      for {:error, title, message} <- results,
          do:
            "- #{code(title)} could not be filed: #{message |> Account.clean() |> String.slice(0, 200)}"

    over =
      if over > 0,
        do: ["- #{over} more proposed than the at most #{@most} a run may file were not filed"],
        else: []

    noted =
      if text?(note),
        do: ["- #{note |> Account.clean() |> String.slice(0, 500)}"],
        else: []

    filed_part = if filed == [], do: [], else: ["Filed, with no label:" | filed]
    other = asked ++ duplicates ++ errors ++ over ++ noted
    filed_part ++ if(other == [], do: [], else: ["Also:" | other])
  end

  defp code(text), do: "`" <> String.replace(text, "`", "'") <> "`"

  defp comment(lines) do
    "**Hephaestium:** this run proposed follow-up tickets. They are filed without a label, so nothing runs them until a person approves each.\n\n" <>
      Enum.join(lines, "\n")
  end
end
