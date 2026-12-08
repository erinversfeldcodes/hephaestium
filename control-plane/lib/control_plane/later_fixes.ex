defmodule ControlPlane.LaterFixes do
  @moduledoc """
  What happened to a change after the run that delivered it: a revert of it, a bug ticket that
  names it, a fix a person made. Each is found in the default branch's commits and the
  repository's bug tickets, linked to the run through the pull request (or the ticket) the
  commit or the ticket names, and kept once however often it is read.

  What is looked for, and what cannot be seen, is stated in the record of this decision; in short,
  only what a commit message or a ticket's text says is read, never what the change did.

  A run delivered a change when it opened a pull request that has a commit on the default branch.
  The numbers a later commit or ticket may name are that pull request's and its ticket's.
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{CodeHost, LaterFix, Repo, Tracker, Workload, Workloads, Clock, Config}

  # How far back the commits and tickets are read. A pass reads this much each time, and what it
  # has already kept is not kept again, so a pass that was missed is made up for by the next.
  @lookback_days 45

  # How long after a change merged a person's commit that names it is still a fix of it.
  @window_days 14

  # How long before the lookback a run may have been made and still have its change named by a
  # commit or ticket in it: a pull request waits for a person to merge it. Runs made before that
  # are not read, so the read does not grow with the history.
  @delivery_slack_days 45

  @kinds ~w(revert follow_up_ticket person_fix)a
  @kind_names Map.new(@kinds, &{Atom.to_string(&1), &1})

  @type counts :: %{
          revert: non_neg_integer(),
          follow_up_ticket: non_neg_integer(),
          person_fix: non_neg_integer()
        }

  @doc "The days a person's commit that names a merged change is taken as a fix of it."
  @spec window_days() :: pos_integer()
  def window_days, do: @window_days

  @doc "Find and keep what came after the changes runs delivered, in each repository."
  @spec detect([String.t()], DateTime.t()) :: [{String.t(), counts() | {:error, String.t()}}]
  def detect(repositories, now \\ DateTime.utc_now()) do
    for repository <- repositories, do: {repository, detect_one(repository, now)}
  end

  @doc "Whether the repository's changes are followed. It is those whose merged tickets are judged."
  @spec enabled() :: [String.t()]
  def enabled, do: Config.list(:settle, :completeness)

  defp detect_one(repository, now) do
    since = Clock.days_ago(now, @lookback_days)
    delivered = delivered(repository, since)

    with {:ok, commits} <- CodeHost.recent_commits(repository, since),
         {:ok, tickets} <- Tracker.tickets_since(repository, "bug", since) do
      found = classify(commits, tickets, delivered)
      keep(repository, found, now)

      Map.new(@kinds, fn kind -> {kind, Enum.count(found, &(&1.kind == Atom.to_string(kind)))} end)
    end
  end

  # The run that delivered each number a later commit or ticket may name. A pull request's number
  # and a ticket's number are kept apart, since they are numbers of two things: `pulls` maps a
  # pull request's number to the run that opened it and `tickets` a ticket's number to the run
  # that opened its pull request. The first run that opened a pull request stands, not a revision
  # of it. Each entry is `%{workload, pull_request}`.
  defp delivered(repository, since) do
    from = Clock.days_ago(since, @delivery_slack_days)

    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and change_run?(w.workload) and w.inserted_at >= ^from and
            fragment("?->'pullRequest'->>'url' IS NOT NULL", w.record),
        order_by: [
          fragment("?->'revision' IS NOT NULL", w.workload),
          w.inserted_at,
          w.id
        ],
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          url: fragment("?->'pullRequest'->>'url'", w.record)
        }
    )
    |> Enum.reduce(%{pulls: %{}, tickets: %{}}, fn run, delivered ->
      case Workloads.pull_request_number(repository, run.url) do
        {:ok, number} ->
          pull = String.to_integer(number)
          entry = %{workload: run.id, pull_request: pull}

          %{
            pulls: Map.put_new(delivered.pulls, pull, entry),
            tickets: Map.put_new(delivered.tickets, run.ticket, entry)
          }

        _ ->
          delivered
      end
    end)
  end

  @doc """
  What the commits and the bug tickets say came after the changes `delivered` names (`%{pulls:,
  tickets:}`, each a map from a number to the run and the pull request), as one map each with its
  kind, what it is, the pull request, the run and when it was. Commits are newest first, as the
  code host lists them.
  """
  @spec classify([map()], [struct()], map()) :: [map()]
  def classify(commits, tickets, delivered) do
    merged = merged_at(commits, delivered)
    shas = Map.new(commits, &{&1.sha, &1})

    from_commits =
      Enum.flat_map(commits, fn commit ->
        case revert(commit, shas) do
          {:reverts, number} -> link(commit.sha, "revert", number, commit.at, delivered)
          :not_a_revert -> person_fix(commit, delivered, merged)
          :ignore -> []
        end
      end)

    from_tickets =
      for ticket <- tickets,
          found = ticket_reference(ticket, delivered, merged),
          do: found

    from_commits ++ from_tickets
  end

  # When each delivered pull request merged: the commit on the default branch that ends with its
  # number, which is what a squash merge writes.
  defp merged_at(commits, delivered) do
    for commit <- commits,
        number = own_number(commit.message),
        Map.has_key?(delivered.pulls, number),
        into: %{},
        do: {number, commit.at}
  end

  defp subject(message), do: message |> String.split("\n", parts: 2) |> hd() |> String.trim()

  # The pull request a commit is the merge of: the number its subject ends with.
  defp own_number(message) do
    case Regex.run(~r/\(#(\d+)\)\s*$/, subject(message)) do
      [_, number] -> String.to_integer(number)
      _ -> nil
    end
  end

  # A revert says what it reverts in its subject (a quoted subject that ends with the number of
  # the change) or in its body (the sha of the commit). A revert of a revert puts a change back and
  # is not one.
  defp revert(commit, shas) do
    subject = subject(commit.message)

    case Regex.run(~r/^Revert "(.*)"$/, subject) do
      [_, "Revert \"" <> _] ->
        :ignore

      [_, quoted] ->
        case own_number(quoted) || reverted_by_sha(commit.message, shas) do
          nil -> :ignore
          number -> {:reverts, number}
        end

      nil ->
        case reverted_by_sha(commit.message, shas) do
          nil -> :not_a_revert
          number -> {:reverts, number}
        end
    end
  end

  # `This reverts commit <sha>`, when that commit is among those read.
  defp reverted_by_sha(message, shas) do
    with [_, sha] <- Regex.run(~r/This reverts commit ([0-9a-f]{40})/, message),
         %{message: reverted} <- shas[sha] do
      own_number(reverted)
    else
      _ -> nil
    end
  end

  @naming ~r/(?:\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?|follow[- ]?ups?\s+(?:to|of|for)|regression\s+(?:from|in|of))\s+#(\d+))|\(#(\d+)\)/i

  # A commit by a person, other than the one that delivers a run's own change, that names a
  # delivered change in the window after it merged.
  defp person_fix(%{author: %{bot: true}}, _delivered, _merged), do: []

  defp person_fix(commit, delivered, merged) do
    own = own_number(commit.message)

    if own && Map.has_key?(delivered.pulls, own) do
      []
    else
      named(commit.message, own)
      |> Enum.find_value([], fn number ->
        with %{pull_request: pull} <- resolve(delivered, number),
             %DateTime{} = merged_on <- merged[pull],
             %DateTime{} = at <- commit.at,
             seconds = DateTime.diff(at, merged_on, :second),
             true <- seconds > 0 and seconds <= @window_days * 86_400 do
          link(commit.sha, "person_fix", number, at, delivered)
        else
          _ -> nil
        end
      end)
    end
  end

  # The numbers a commit's text names, in the order it names them, leaving out the number the
  # subject ends with when that is the commit's own pull request.
  defp named(message, own) do
    last_marker = ~r/\(#\d+\)\s*$/
    subject = subject(message)
    rest = message |> String.split("\n", parts: 2) |> Enum.drop(1) |> Enum.join("\n")
    text = String.replace(subject, last_marker, if(own, do: "", else: "\\0")) <> "\n" <> rest

    for [_ | groups] <- Regex.scan(@naming, text),
        number <- groups,
        number != "",
        do: String.to_integer(number)
  end

  # A bug ticket that names a delivered change, made after the change merged, where when it
  # merged is known. It is linked to the change it names first.
  defp ticket_reference(ticket, delivered, merged) do
    text = "#{ticket.title}\n#{ticket.body}"

    ~r/(?<![\w\/])#(\d+)\b/
    |> Regex.scan(text)
    |> Enum.find_value(fn [_, number] ->
      number = String.to_integer(number)

      with true <- number != ticket.key,
           %{} = entry <- resolve(delivered, number),
           true <- made_after?(ticket.created_at, merged[entry.pull_request]) do
        %{
          kind: "follow_up_ticket",
          ref: Integer.to_string(ticket.key),
          pull_request: entry.pull_request,
          workload: entry.workload,
          at: ticket.created_at
        }
      else
        _ -> nil
      end
    end)
  end

  defp made_after?(%DateTime{} = made, %DateTime{} = merged),
    do: DateTime.compare(made, merged) != :lt

  defp made_after?(_, _), do: true

  # What a number in a commit's or a ticket's text names. On the code host a pull request and a
  # ticket share one numbering, so at most one is there; where two trackers make both, the pull
  # request is taken, since it is a change that a later fix follows.
  defp resolve(delivered, number), do: delivered.pulls[number] || delivered.tickets[number]

  defp link(ref, kind, number, at, delivered) do
    case resolve(delivered, number) do
      %{workload: workload, pull_request: pull} ->
        [%{kind: kind, ref: ref, pull_request: pull, workload: workload, at: at}]

      nil ->
        []
    end
  end

  defp usec(%DateTime{} = at), do: DateTime.add(at, 0, :microsecond)

  defp keep(repository, found, now) do
    rows =
      for item <- found,
          item.at do
        %{
          repository: repository,
          kind: item.kind,
          ref: item.ref,
          delivered_pull_request: item.pull_request,
          workload_id: item.workload,
          at: usec(item.at),
          detected_at: usec(now)
        }
      end

    Repo.insert_all(LaterFix, rows,
      on_conflict: :nothing,
      conflict_target: [:repository, :kind, :ref]
    )
  end

  @doc """
  For each run, how many reverts, bug tickets and person's fixes came after the change it
  delivered. Every run asked about is in the answer, with zeros when nothing came after it.
  """
  @spec counts_for([Ecto.UUID.t()]) :: %{Ecto.UUID.t() => counts()}
  def counts_for(workload_ids) do
    zeros = Map.new(@kinds, &{&1, 0})
    base = Map.new(workload_ids, &{&1, zeros})

    Repo.all(
      from l in LaterFix,
        where: l.workload_id in ^workload_ids,
        group_by: [l.workload_id, l.kind],
        select: {l.workload_id, l.kind, count()}
    )
    |> Enum.reduce(base, fn {id, kind, count}, acc ->
      Map.update!(acc, id, &Map.put(&1, Map.fetch!(@kind_names, kind), count))
    end)
  end
end
