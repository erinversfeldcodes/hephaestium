defmodule ControlPlane.DoubleLabels do
  @moduledoc """
  Putting right a ticket that carries two state labels. Setting a state removes the others, so
  new ones are not made; what is here is for those made before that, and any a lost write
  leaves, whether the ticket's run is long settled or the ticket closed.

  They are found by asking the tracker for the tickets that have both labels of each pair of
  the four states: six calls for each repository on each pass, one page of ten tickets for each
  pair, so that one pass is bounded however many there are. Each pass reads the page after the
  one the last read, and the first again after the last, so that tickets which cannot be put
  right do not hide the ones behind them.
  """

  import Ecto.Query

  require Logger

  alias ControlPlane.{PullRequests, Repo, SettleAnnouncement, Tickets, Tracker, Workload}

  @doc "The pairs of state labels, each of which is looked for."
  @spec pairs() :: [[String.t()]]
  def pairs do
    states = Tickets.states()
    for {a, i} <- Enum.with_index(states), b <- Enum.drop(states, i + 1), do: [a, b]
  end

  @doc "Correct the tickets of these repositories that carry two state labels."
  @spec correct([String.t()]) :: :ok
  def correct(repositories) do
    for repository <- repositories, ticket <- doubled(repository) do
      correct_one(repository, ticket)
    end

    :ok
  end

  # Each ticket once, however many pairs it shows up under.
  defp doubled(repository) do
    pairs()
    |> Enum.flat_map(fn pair ->
      page = page_of(repository, pair)

      case Tracker.tickets_labelled(repository, pair, page) do
        {:ok, tickets, more?} ->
          keep_page(repository, pair, if(more?, do: page + 1, else: 1))
          tickets

        {:error, message} ->
          Logger.warning("could not look for double labels in #{repository}: #{message}")
          []
      end
    end)
    |> Enum.uniq_by(& &1.key)
  end

  defp page_of(repository, pair) do
    Repo.one(
      from p in "label_scan_pages",
        where: p.repository == ^repository and p.labels == ^Enum.join(pair, ","),
        select: p.page
    ) || 1
  end

  defp keep_page(repository, pair, page) do
    Repo.insert_all(
      "label_scan_pages",
      [%{repository: repository, labels: Enum.join(pair, ","), page: page}],
      on_conflict: {:replace, [:page]},
      conflict_target: [:repository, :labels]
    )
  end

  defp correct_one(repository, ticket) do
    case right_state(repository, ticket.key) do
      :unknown ->
        Logger.info(
          "#{repository}##{ticket.key} has two state labels and neither can be chosen; left"
        )

      state ->
        with {:error, message} <- Tickets.keep_state(repository, ticket.key, ticket.labels, state) do
          Logger.warning("could not correct #{repository}##{ticket.key}: #{message}")
        end
    end
  end

  # The state the ticket's newest run and the settling of its pull request say: a label, nil
  # for none, or unknown, in which case nothing is touched.
  defp right_state(repository, number) do
    newest =
      Repo.one(
        from w in Workload,
          where:
            w.repository == ^repository and w.ticket_number == ^number and
              is_nil(fragment("?->'review'", w.workload)) and
              is_nil(fragment("?->'completeness'", w.workload)) and
              is_nil(fragment("?->'gap'", w.workload)),
          order_by: [desc: w.inserted_at, desc: w.id],
          limit: 1
      )

    case newest do
      nil -> :unknown
      %{state: state} when state in ["failed", "timed_out"] -> "heph:failed"
      %{state: "blocked"} -> "heph:blocked"
      %{state: "cancelled"} -> nil
      %{state: state} when state in ["preparing", "running", "gating"] -> "heph:running"
      %{state: "completed", settled_at: nil} -> "heph:running"
      %{state: "completed"} = workload -> settled_state(workload)
      _ -> :unknown
    end
  end

  # What the pass that settled the pull request last said of it.
  defp settled_state(workload) do
    with %{"pullRequest" => %{"url" => url}} <- workload.record,
         [_, number] <- Regex.run(~r{/pull/(\d+)$}, url) do
      announced =
        Repo.one(
          from a in SettleAnnouncement,
            where:
              a.repository == ^workload.repository and a.number == ^String.to_integer(number),
            order_by: [desc: a.announced_at],
            limit: 1,
            select: a.state
        )

      case announced do
        "done" -> "heph:done"
        state when state in ["failed", "review_failed", "conflicted"] -> "heph:failed"
        "abandoned" -> nil
        nil -> merged(workload)
        _ -> :unknown
      end
    else
      _ -> :unknown
    end
  end

  defp merged(workload) do
    ticket = {workload.repository, workload.ticket_number}

    case PullRequests.for_tickets([ticket])[ticket] do
      %{state: "merged"} -> "heph:done"
      _ -> :unknown
    end
  end
end
