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

  Every measure says how many tickets it is known for and how many it is not. A number that
  would be a mean of the ones that are known is never given without that count beside it.
  """

  import Ecto.Query

  alias ControlPlane.{LaterFixes, PullRequests, Repo, SpendEntry, Workload, Workloads}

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
    since = DateTime.add(now, -days * 86_400, :second)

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
    first_runs =
      from w in Workload,
        group_by: [w.repository, w.ticket_number],
        having: min(w.inserted_at) >= ^since,
        select: %{repository: w.repository, ticket_number: w.ticket_number}

    workloads =
      Repo.all(
        from w in Workload,
          join: k in subquery(first_runs),
          on: k.repository == w.repository and k.ticket_number == w.ticket_number,
          order_by: [w.inserted_at, w.id],
          select: %{
            id: w.id,
            repository: w.repository,
            number: w.ticket_number,
            state: w.state,
            at: w.inserted_at,
            kind:
              fragment(
                "(select k from unnest(?::text[]) with ordinality as t(k, n) where jsonb_exists(?, k) order by n limit 1)",
                type(^ControlPlane.WorkloadKind.fields(), {:array, :string}),
                w.workload
              ),
            lens: fragment("?->'review'->>'lens'", w.workload),
            body_length: fragment("char_length(?->'ticket'->>'body')", w.workload),
            sub_issues: fragment("?->'ticket'->>'subIssues'", w.workload),
            skills: fragment("?->'skills'", w.record),
            models: fragment("?->'modelsAnswered'", w.record),
            tag: fragment("?->'provenance'->>'athenaeumTag'", w.record),
            review_verdict: fragment("?->'review'->>'verdict'", w.record),
            verdict: fragment("?->'completeness'->>'verdict'", w.record),
            pull_request: fragment("?->'pullRequest'", w.record)
          }
      )

    keys = workloads |> Enum.map(&{&1.repository, &1.number}) |> Enum.uniq()
    pulls = PullRequests.for_tickets(keys)
    spent = dollars(keys)
    later = LaterFixes.counts_for(Enum.map(workloads, & &1.id))
    read = LaterFixes.enabled()

    workloads
    |> Enum.group_by(&{&1.repository, &1.number})
    |> Enum.map(fn {{repository, _} = key, runs} ->
      ticket(key, runs, pulls[key], spent[key], {later, repository in read})
    end)
  end

  # What came after the change of a ticket whose pull request merged, summed over the runs that
  # delivered it. Unknown (nil), never zero, for a ticket of a repository that is not read, and
  # for one whose change has not merged, since nothing can have come after it.
  defp later_fixes_of(runs, merged_at, {counts, true}) when not is_nil(merged_at) do
    Enum.reduce(runs, %{revert: 0, follow_up_ticket: 0, person_fix: 0}, fn run, total ->
      Map.merge(total, counts[run.id], fn _kind, a, b -> a + b end)
    end)
  end

  defp later_fixes_of(_runs, _merged_at, _read), do: nil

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
      release: implementations |> Enum.find_value(& &1.tag) |> blank(),
      lenses: reviews |> Enum.map(& &1.lens) |> Enum.reject(&is_nil/1) |> Enum.uniq(),
      rounds:
        reviews
        |> Enum.group_by(& &1.lens)
        |> Map.new(fn {lens, reviews} -> {lens, rounds_until_approval(reviews)} end),
      rework: Enum.count(runs, &(&1.kind == "revision")),
      cost_usd: usd,
      hours_to_merge: merged_at && DateTime.diff(merged_at, first.at, :second) / 3600,
      delivery: delivery(runs, pull),
      post_merge: merged_at && post_merge(runs, merged_at),
      later_fixes: later_fixes_of(runs, merged_at, later),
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

  defp blank(""), do: nil
  defp blank(value), do: value

  # Decided is merged or not: a pull request that merged, one that was closed, or a ticket whose
  # newest run that makes the change ended without one and nothing is left to run. Anything else
  # is still open, and is neither counted for nor against.
  defp delivery(_runs, %{state: "merged"}), do: :delivered
  defp delivery(_runs, %{state: "closed"}), do: :not_delivered

  defp delivery(runs, nil) do
    active = ControlPlane.WorkloadState.active()
    ended_badly = ControlPlane.WorkloadState.failed() ++ ["cancelled"]

    newest_change =
      runs |> Enum.filter(&(&1.kind in [nil, "revision"])) |> List.last()

    if newest_change != nil and newest_change.state in ended_badly and
         Enum.all?(runs, &(&1.state not in active)),
       do: :not_delivered,
       else: :open
  end

  defp delivery(_runs, _open), do: :open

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
    merged = Enum.filter(tickets, &(&1.delivery == :delivered))

    judged = fn verdict -> Enum.count(merged, &(&1.post_merge == verdict)) end
    decided = Enum.sum(Enum.map([:met, :not_met, :owed, :other], judged))

    %{
      name: name,
      tickets: length(tickets),
      delivery: %{
        delivered: delivered,
        not_delivered: not_delivered,
        open: length(tickets) - delivered - not_delivered,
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
      later_fixes: later_fixes_row(tickets)
    }
  end

  # What came after the merged tickets of a row: how many are known and how many are not, and the
  # count of each kind over the known, and how many had at least one.
  defp later_fixes_row(tickets) do
    known = for %{later_fixes: %{} = counts} <- tickets, do: counts

    %{
      known: length(known),
      unknown: length(tickets) - length(known),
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

  defp rate(_part, 0), do: nil
  defp rate(part, whole), do: Float.round(part / whole, 3)

  # The tickets a measure is known for and the ones it is not, and the mean and median of the
  # known: nothing is filled in for the others.
  defp stat(values) do
    known = Enum.reject(values, &is_nil/1)

    %{
      known: length(known),
      unknown: length(values) - length(known),
      mean: if(known == [], do: nil, else: Float.round(Enum.sum(known) / length(known), 3)),
      median: median(known)
    }
  end

  defp median([]), do: nil

  defp median(values) do
    sorted = Enum.sort(values)
    middle = div(length(sorted), 2)

    if rem(length(sorted), 2) == 1,
      do: Float.round(Enum.at(sorted, middle) * 1.0, 3),
      else: Float.round((Enum.at(sorted, middle - 1) + Enum.at(sorted, middle)) / 2, 3)
  end

  defp counts(tickets, field, bands) do
    found = Enum.frequencies_by(tickets, &Map.fetch!(&1, field))
    Map.new(bands, &{String.to_atom(&1), Map.get(found, &1, 0)})
  end

  defp band(lines, {small, _large}) when lines < small, do: "small"
  defp band(lines, {_small, large}) when lines < large, do: "medium"
  defp band(_lines, _bands), do: "large"
end
