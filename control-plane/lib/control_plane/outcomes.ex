defmodule ControlPlane.Outcomes do
  @moduledoc """
  What the work came to, compared by the skill, the lens, the Athenaeum release and the model it
  was done under, from what the control plane already keeps and nothing it would have to guess.
  What each measure means, and where a group's membership comes from, is decided in the
  record of the decision on outcomes; this module is that decision as code.

  The unit is a ticket: its runs together. A ticket is in the window when its first run was
  made in it. A ticket is counted under every skill, lens or model it had, so the sample sizes
  of a grouping can add up to more than the tickets, and a ticket with none of them recorded is
  under `unknown`, never under a guess.

  A ticket whose change merged onto a base whose checks were already red is left out of the
  comparison of failures (what came after the merge, and the verdict made after it): the failure
  may be the base's. A base that could not be read is `unknown`; it is counted, and said to be
  unknown, never taken for green.

  Every measure says how many tickets it is known for and how many it is not. A number that
  would be a mean of the ones that are known is never given without that count beside it.
  """

  import Ecto.Query

  alias ControlPlane.{
    LaterFixes,
    PullRequests,
    Repo,
    SpendEntry,
    Workloads,
    Stats,
    Clock,
    Text
  }

  @groups ~w(skill lens release model)

  # Lines changed (added and deleted) that end each band of a change; the line below the first
  # is small, from it to below the second is medium, and from the second is large.
  @change_bands {100, 500}
  # Characters of a ticket's body that end each band of a ticket's size.
  @ticket_bands {1_000, 4_000}

  @change_sizes ~w(small medium large unknown)
  @ticket_sizes ~w(small medium large epic unknown)

  @max_days 366

  @doc "The four ways outcomes are grouped."
  @spec groups() :: [String.t()]
  def groups, do: @groups

  @doc "The most days one report may look back."
  @spec max_days() :: pos_integer()
  def max_days, do: @max_days

  @doc "The bands a change's size and a ticket's size are put in, with where each ends, for a reader to be told."
  @spec bands() :: map()
  def bands do
    {small_change, large_change} = @change_bands
    {small_ticket, large_ticket} = @ticket_bands

    %{
      change: %{
        measured_by: "lines added plus lines deleted, of the pull request as first opened",
        small: "fewer than #{small_change} lines",
        medium: "#{small_change} to #{large_change - 1} lines",
        large: "#{large_change} lines or more",
        unknown: "no size was recorded"
      },
      ticket: %{
        measured_by: "characters in the ticket's body as it was approved",
        small: "fewer than #{small_ticket} characters",
        medium: "#{small_ticket} to #{large_ticket - 1} characters",
        large: "#{large_ticket} characters or more",
        epic: "the tracker records sub-issues under it, whatever its length",
        unknown: "the body was not recorded"
      }
    }
  end

  @type filters :: [change_size: String.t() | nil, ticket_size: String.t() | nil]

  @doc """
  The outcomes of the tickets first run in the last `days`, grouped. `filters` keep only the
  tickets of one change size or one ticket size, so that like is compared with like.
  """
  @spec report(String.t(), pos_integer(), filters(), DateTime.t()) ::
          map() | {:error, :group | :change_size | :ticket_size}
  def report(group, days, filters \\ [], now \\ DateTime.utc_now()) do
    with :ok <- check(group in @groups, :group),
         :ok <- check(filters[:change_size] in [nil | @change_sizes], :change_size),
         :ok <- check(filters[:ticket_size] in [nil | @ticket_sizes], :ticket_size) do
      build(group, days, filters, now)
    end
  end

  defp check(true, _why), do: :ok
  defp check(false, why), do: {:error, why}

  defp build(group, days, filters, now) do
    since = Clock.days_ago(now, days)

    tickets =
      since
      |> summaries()
      |> Enum.filter(&wanted?(&1, filters))

    rows =
      tickets
      |> memberships(group)
      |> Enum.group_by(&elem(&1, 0), &elem(&1, 1))
      |> Enum.map(fn {name, members} -> row(name, members, group) end)
      |> Enum.sort_by(&{-&1.tickets, &1.name})

    %{
      group: group,
      days: days,
      since: since,
      tickets: length(tickets),
      left_out_for_red_base: Enum.count(tickets, &(&1.base_checks == "red")),
      filters: %{
        change_size: Keyword.get(filters, :change_size),
        ticket_size: Keyword.get(filters, :ticket_size)
      },
      bands: bands(),
      all: row("all", tickets, group),
      groups: rows,
      later_fixes: later_fixes_status()
    }
  end

  # Whether any repository is read for what came after a merge, and for how long after it a
  # person's commit is counted. A ticket of a repository that is not read has no figure.
  defp later_fixes_status do
    case LaterFixes.enabled() do
      [] ->
        %{status: "not_read", window_days: LaterFixes.window_days(), repositories: []}

      repositories ->
        %{status: "measured", window_days: LaterFixes.window_days(), repositories: repositories}
    end
  end

  defp wanted?(ticket, filters) do
    matches?(ticket.change_size, filters[:change_size]) and
      matches?(ticket.ticket_size, filters[:ticket_size])
  end

  defp matches?(_band, nil), do: true
  defp matches?(band, wanted), do: band == wanted

  # --- what each ticket is -------------------------------------------------------------

  # One map for each ticket whose first run was made on or after `since`, with everything the
  # measures read; nothing here is computed from a guess.
  defp summaries(since) do
    workloads = Workloads.runs_of_tickets_begun_since(since)

    keys = workloads |> Enum.map(&{&1.repository, &1.number}) |> Enum.uniq()
    pulls = PullRequests.for_tickets(keys, base_checks: true)
    spent = dollars(keys)
    later = LaterFixes.counts_for(Enum.map(workloads, & &1.id))
    read = LaterFixes.enabled()

    workloads
    |> Enum.group_by(&{&1.repository, &1.number})
    |> Enum.map(fn {{repository, _} = key, runs} ->
      ticket(key, runs, pulls[key], spent[key], {later, repository in read})
    end)
  end

  # The state of the default branch's checks at the base a merged ticket's change went onto:
  # `green`, `red`, or `unknown` where it was not read or could not be. None for a ticket whose
  # change has not merged, since it went onto nothing.
  defp base_checks(%{state: "merged", base_checks: base}), do: base
  defp base_checks(_), do: nil

  # What came after the change of a ticket whose pull request merged, summed over the runs that
  # delivered it. Unknown (nil), never zero, for a ticket of a repository that is not read, and
  # for one whose change has not merged, since nothing can have come after it. `:left_out` for
  # one that merged onto a red base.
  defp later_fixes_of(_runs, merged_at, {_counts, true}, "red") when not is_nil(merged_at),
    do: :left_out

  defp later_fixes_of(runs, merged_at, {counts, true}, _base) when not is_nil(merged_at) do
    Enum.reduce(runs, %{revert: 0, follow_up_ticket: 0, person_fix: 0}, fn run, total ->
      Map.merge(total, counts[run.id], fn _kind, a, b -> a + b end)
    end)
  end

  defp later_fixes_of(_runs, _merged_at, _read, _base), do: nil

  # What the ledger holds in dollars for each ticket; a ticket with none is not in the map.
  defp dollars([]), do: %{}

  defp dollars(keys) do
    Repo.all(
      from e in Workloads.for_tickets(SpendEntry, keys),
        where: e.unit == "usd",
        group_by: [e.repository, e.ticket_number],
        select: {e.repository, e.ticket_number, sum(e.amount)}
    )
    |> Map.new(fn {repository, number, amount} -> {{repository, number}, amount} end)
  end

  defp ticket({repository, number}, runs, pull, usd, later) do
    # The runs that make or fix the change; a review, a judgement and a gap step do not.
    changes = Enum.filter(runs, &(&1.kind in [nil, "revision"]))
    implementations = Enum.filter(runs, &is_nil(&1.kind))
    first = List.first(runs)
    reviews = Enum.filter(runs, &(&1.kind == "review" and &1.review_verdict != nil))
    merged_at = pull && pull.merged_at

    %{
      repository: repository,
      number: number,
      skills: changes |> Enum.flat_map(&skill_names/1) |> Enum.uniq(),
      models: changes |> Enum.flat_map(&List.wrap(&1.models)) |> Enum.uniq(),
      release: implementations |> Enum.find_value(& &1.tag) |> Text.blank(),
      lenses: reviews |> Enum.map(& &1.lens) |> Enum.reject(&is_nil/1) |> Enum.uniq(),
      rounds:
        reviews
        |> Enum.group_by(& &1.lens)
        |> Map.new(fn {lens, reviews} -> {lens, rounds_until_approval(reviews)} end),
      rework: Enum.count(runs, &(&1.kind == "revision")),
      cost_usd: usd,
      hours_to_merge: merged_at && DateTime.diff(merged_at, first.at, :second) / 3600,
      delivery: delivery(runs, pull),
      base_checks: base_checks(pull),
      post_merge: merged_at && post_merge(runs, merged_at),
      later_fixes: later_fixes_of(runs, merged_at, later, base_checks(pull)),
      change_size: change_size(implementations),
      ticket_size: ticket_size(first)
    }
  end

  # A round is a review that gave a verdict, counted up to and with the one that approved; a
  # review of the same lens after that is of a pull request that changed since, not a round of it.
  defp rounds_until_approval(reviews) do
    {before, approved} = Enum.split_while(reviews, &(&1.review_verdict != "approved"))
    length(before) + min(length(approved), 1)
  end

  defp change_band(nil), do: "unknown"
  defp change_band(lines), do: band(lines, @change_bands)

  defp skill_names(%{skills: skills}) when is_list(skills),
    do: for(%{"name" => name} <- skills, is_binary(name), do: name)

  defp skill_names(_), do: []

  # Decided is merged or not: a pull request that merged, one that was closed, or a ticket whose
  # newest run that makes the change ended without one and nothing is left to run. Anything else
  # is still open, and is neither counted for nor against.
  #
  # A ticket whose goal another pull request landed is neither: its own pull request was closed
  # because the base already had its change, so it is not a failure, and it delivered nothing.
  defp delivery(runs, pull) do
    if Enum.any?(runs, & &1.landed),
      do: :met_elsewhere,
      else: decided_delivery(runs, pull)
  end

  defp decided_delivery(_runs, %{state: "merged"}), do: :delivered
  defp decided_delivery(_runs, %{state: "closed"}), do: :not_delivered

  defp decided_delivery(runs, nil) do
    active = ControlPlane.WorkloadState.active()
    ended_badly = ControlPlane.WorkloadState.failed() ++ ["cancelled"]

    newest_change =
      runs |> Enum.filter(&(&1.kind in [nil, "revision"])) |> List.last()

    if newest_change != nil and newest_change.state in ended_badly and
         Enum.all?(runs, &(&1.state not in active)),
       do: :not_delivered,
       else: :open
  end

  defp decided_delivery(_runs, _open), do: :open

  # The newest judgement of whether the goal is met that was made once the pull request had
  # merged. One made before is the evidence the merge was made on, not what came of it.
  defp post_merge(runs, merged_at) do
    runs
    |> Enum.filter(&(&1.kind == "completeness" and &1.verdict != nil))
    |> Enum.filter(&(DateTime.compare(&1.at, merged_at) != :lt))
    |> List.last()
    |> case do
      nil -> :unjudged
      %{verdict: "met"} -> :met
      %{verdict: "not_met"} -> :not_met
      %{verdict: "owed"} -> :owed
      _ -> :other
    end
  end

  # The size of the change as the first run that opened a pull request delivered it. A revision
  # adds to a branch that already had the change, so its own would be only what it added.
  defp change_size(implementations) do
    implementations
    |> Enum.find_value(fn %{pull_request: pull} ->
      case pull do
        %{"filesChanged" => files} = pull when is_integer(files) and files > 0 ->
          (pull["linesAdded"] || 0) + (pull["linesDeleted"] || 0)

        _ ->
          nil
      end
    end)
    |> change_band()
  end

  defp ticket_size(%{sub_issues: sub, body_length: length}) do
    cond do
      is_binary(sub) and match?({n, ""} when n > 0, Integer.parse(sub)) -> "epic"
      is_nil(length) -> "unknown"
      true -> band(length, @ticket_bands)
    end
  end

  # --- groups, and the measures of each ------------------------------------------------

  # Each ticket under each name it has in the grouping; what it has none of is `unknown`.
  defp memberships(tickets, group) do
    for ticket <- tickets, name <- names(ticket, group), do: {name, ticket}
  end

  defp names(ticket, "skill"), do: or_unknown(ticket.skills)
  defp names(ticket, "lens"), do: or_unknown(ticket.lenses)
  defp names(ticket, "release"), do: or_unknown(List.wrap(ticket.release))
  defp names(ticket, "model"), do: or_unknown(ticket.models)

  defp or_unknown([]), do: ["unknown"]
  defp or_unknown(names), do: names

  defp row(name, tickets, group) do
    delivered = Enum.count(tickets, &(&1.delivery == :delivered))
    not_delivered = Enum.count(tickets, &(&1.delivery == :not_delivered))
    met_elsewhere = Enum.count(tickets, &(&1.delivery == :met_elsewhere))
    # What came of a merge is compared over the tickets whose base was not red.
    merged = Enum.filter(tickets, &(&1.delivery == :delivered and &1.base_checks != "red"))

    judged = fn verdict -> Enum.count(merged, &(&1.post_merge == verdict)) end
    decided = Enum.sum(Enum.map([:met, :not_met, :owed, :other], judged))

    %{
      name: name,
      tickets: length(tickets),
      delivery: %{
        delivered: delivered,
        not_delivered: not_delivered,
        met_elsewhere: met_elsewhere,
        open: length(tickets) - delivered - not_delivered - met_elsewhere,
        rate: rate(delivered, delivered + not_delivered)
      },
      review_rounds: stat(Enum.map(tickets, &rounds(&1, group, name))),
      rework: stat(Enum.map(tickets, & &1.rework)),
      cost_usd: stat(Enum.map(tickets, & &1.cost_usd)),
      hours_to_merge: stat(Enum.map(tickets, & &1.hours_to_merge)),
      post_merge: %{
        met: judged.(:met),
        not_met: judged.(:not_met),
        owed: judged.(:owed),
        other: judged.(:other),
        unjudged: judged.(:unjudged),
        rate: rate(judged.(:met), decided)
      },
      change_sizes: counts(tickets, :change_size, @change_sizes),
      ticket_sizes: counts(tickets, :ticket_size, @ticket_sizes),
      later_fixes: later_fixes_row(tickets),
      base_checks: base_checks_row(tickets)
    }
  end

  # The base state of the merged tickets of a row, and how many of them it leaves out of the
  # comparison of failures for it.
  defp base_checks_row(tickets) do
    found = Enum.frequencies_by(tickets, & &1.base_checks)

    %{
      green: Map.get(found, "green", 0),
      red: Map.get(found, "red", 0),
      unknown: Map.get(found, "unknown", 0),
      left_out: Map.get(found, "red", 0)
    }
  end

  # What came after the merged tickets of a row: how many are known and how many are not, and the
  # count of each kind over the known, and how many had at least one.
  defp later_fixes_row(tickets) do
    known = for %{later_fixes: %{} = counts} <- tickets, do: counts
    left_out = Enum.count(tickets, &(&1.later_fixes == :left_out))

    %{
      known: length(known),
      unknown: length(tickets) - length(known) - left_out,
      left_out: left_out,
      revert: known |> Enum.map(& &1.revert) |> Enum.sum(),
      follow_up_ticket: known |> Enum.map(& &1.follow_up_ticket) |> Enum.sum(),
      person_fix: known |> Enum.map(& &1.person_fix) |> Enum.sum(),
      with_any: Enum.count(known, &(&1.revert + &1.follow_up_ticket + &1.person_fix > 0))
    }
  end

  # How many times the lens read the ticket again: for a row of one lens, that lens's reviews;
  # for any other, the most reviews any one lens made. A ticket nothing reviewed is unknown.
  defp rounds(ticket, "lens", name) when name not in ["all", "unknown"],
    do: Map.get(ticket.rounds, name)

  defp rounds(%{rounds: rounds}, _group, _name) when map_size(rounds) == 0, do: nil
  defp rounds(%{rounds: rounds}, _group, _name), do: rounds |> Map.values() |> Enum.max()

  defp rate(part, whole), do: part |> Stats.ratio(whole) |> Stats.round_to(3)

  # The tickets a measure is known for and the ones it is not, and the mean and median of the
  # known: nothing is filled in for the others.
  defp stat(values) do
    known = Enum.reject(values, &is_nil/1)

    %{
      known: length(known),
      unknown: length(values) - length(known),
      mean: known |> Stats.mean() |> Stats.round_to(3),
      median: known |> Stats.median() |> Stats.round_to(3)
    }
  end

  defp counts(tickets, field, bands) do
    found = Enum.frequencies_by(tickets, &Map.fetch!(&1, field))
    Map.new(bands, &{String.to_atom(&1), Map.get(found, &1, 0)})
  end

  defp band(lines, {small, _large}) when lines < small, do: "small"
  defp band(lines, {_small, large}) when lines < large, do: "medium"
  defp band(_lines, _bands), do: "large"
end
