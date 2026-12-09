defmodule ControlPlane.Sim.Report do
  @moduledoc """
  What a run says, as data and as the two files kept under `control-plane/sim/reports/`: a JSON
  document for a machine and a short text for a person, both naming the seed that repeats the
  plan. Nothing in either depends on the date or the time of day, so a report of the same plan
  reads the same, apart from the counts that depend on how concurrent requests interleaved.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, Sim.Audit, Sim.Journal, Workload}

  @shown 8

  @doc "The result of a run: the config, the violations, a verdict for each hypothesis and the counts."
  def build(config, violations, truth, state) do
    by_hypothesis = Enum.group_by(violations, & &1.hypothesis)

    hypotheses =
      for {id, statement} <- Audit.hypotheses() do
        found = Map.get(by_hypothesis, id, [])

        %{
          id: id,
          statement: statement,
          held: found == [],
          violations: length(found),
          examples: found |> Enum.take(@shown) |> Enum.map(& &1.detail)
        }
      end

    %{
      config: Map.drop(config, [:report_dir]),
      violations: violations,
      hypotheses: hypotheses,
      stats: stats(truth, state)
    }
  end

  defp stats(truth, state) do
    claims = Journal.all(:claim)
    requests = Journal.all(:request)

    %{
      ticks: state.config.ticks,
      drain_rounds: state.drain_rounds,
      workloads: Repo.aggregate(Workload, :count),
      final_states:
        Repo.all(from w in Workload, group_by: w.state, select: {w.state, count()})
        |> Map.new()
        |> Enum.sort()
        |> Map.new(),
      claims_granted: Enum.count(claims, &(&1.status == 200)),
      fates: claims |> Enum.filter(& &1[:fate]) |> Enum.frequencies_by(& &1.fate) |> sorted(),
      claims_twice: Enum.count(claims, &(&1[:twice] == true)),
      requests: requests |> Enum.frequencies_by(&"#{&1.op} #{&1.status}") |> sorted(),
      leases_lapsed_by_the_clock: length(Journal.all(:lapse)),
      final_lapses: Enum.sum(for %{workloads: n} <- Journal.all(:final_lapse), do: n),
      code_host_faults: truth.faults |> Enum.frequencies_by(&"#{&1.op} #{&1.kind}") |> sorted(),
      code_host_calls: truth.calls |> Enum.sort() |> Map.new(),
      settle_passes_killed: length(Journal.all(:settle_killed)),
      pull_requests: map_size(truth.prs),
      merged: Enum.count(truth.prs, fn {_, pr} -> pr.state == :merged end),
      red_merges: Enum.count(truth.main, & &1.red),
      reverts: Enum.count(truth.main, &Map.has_key?(&1, :reverted)),
      notice_tickets: length(truth.tickets),
      epic_races:
        for(
          %{what: what, results: results} <- Journal.all(:race),
          do: "#{what} #{inspect(results)}"
        )
    }
  end

  defp sorted(map), do: map |> Enum.sort() |> Map.new()

  @doc "Write the report as `<name>-seed<seed>-w<workers>.json` and `.txt` in `dir`. Returns the paths."
  def write(result, dir) do
    File.mkdir_p!(dir)
    c = result.config
    base = Path.join(dir, "#{c.name}-seed#{c.seed}-w#{c.workers}")

    json = %{
      seed: c.seed,
      workers: c.workers,
      tickets: c.tickets,
      epics: c.epics,
      ticks: c.ticks,
      fault_percent: c.fault_percent,
      plants: c.plants,
      hypotheses: result.hypotheses,
      stats: result.stats
    }

    File.write!(base <> ".json", Jason.encode!(json, pretty: true) <> "\n")
    File.write!(base <> ".txt", text(result))
    [base <> ".json", base <> ".txt"]
  end

  @doc "The short text of a result."
  def text(result) do
    c = result.config
    held = Enum.count(result.hypotheses, & &1.held)

    head = """
    simulation #{c.name}: seed #{c.seed}, #{c.workers} workers, #{c.tickets} tickets, #{c.epics} epics, #{c.ticks} ticks, #{c.fault_percent}% of code host calls failing
    planted faults: #{if c.plants == [], do: "none", else: Enum.join(c.plants, ", ")}
    repeat the plan with: HEPH_SIM_SEED=#{c.seed} HEPH_SIM_WORKERS=#{c.workers} mix sim
    hypotheses held: #{held} of #{length(result.hypotheses)}

    """

    lines =
      for h <- result.hypotheses do
        mark = if h.held, do: "held    ", else: "VIOLATED"
        first = "#{mark} #{h.id}: #{h.statement}"

        if h.held,
          do: first,
          else: Enum.join([first | Enum.map(h.examples, &"           - #{&1}")], "\n")
      end

    stats = result.stats

    counts = """


    workloads #{stats.workloads}: #{inspect(stats.final_states)}
    claims granted #{stats.claims_granted} (a worker claimed twice at once #{stats.claims_twice} times)
    fates: #{inspect(stats.fates)}
    requests: #{inspect(stats.requests)}
    leases ended by the clock: #{stats.leases_lapsed_by_the_clock}, and at the end of the run: #{stats.final_lapses}
    code host faults injected: #{inspect(stats.code_host_faults)}
    pull requests #{stats.pull_requests}, merged #{stats.merged}, merges that turned the default branch red #{stats.red_merges}, reverts #{stats.reverts}, notice tickets #{stats.notice_tickets}
    settle passes killed in a call to the code host, then the control plane restarted: #{stats.settle_passes_killed}
    epic races: #{Enum.join(stats.epic_races, "; ")}
    """

    head <> Enum.join(lines, "\n") <> counts
  end
end
