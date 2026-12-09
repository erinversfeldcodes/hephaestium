defmodule ControlPlane.SimTest do
  @moduledoc """
  The simulation of many workers, audited. At its small size it runs in the default suite: a few
  workers, a fixed seed, a few seconds. `HEPH_SIM_SIZE=full` (or `mix sim`) runs the full size on
  demand and writes its reports under `sim/reports/`. `HEPH_SIM_SEED` and `HEPH_SIM_WORKERS` repeat
  one run. See `docs/simulation.md`.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.Sim
  alias ControlPlane.Sim.{GitHub, Report, Rng}

  @moduletag :sim
  @moduletag timeout: 3_600_000

  @worker_counts [2, 4, 8, 12]
  @small_seed 7
  @full_seeds [1, 2, 3]

  defp full?, do: System.get_env("HEPH_SIM_SIZE") == "full"

  defp wanted?(workers) do
    case System.get_env("HEPH_SIM_WORKERS") do
      nil -> true
      count -> String.to_integer(count) == workers
    end
  end

  defp seeds do
    case System.get_env("HEPH_SIM_SEED") do
      nil -> if full?(), do: @full_seeds, else: [@small_seed]
      seed -> [String.to_integer(seed)]
    end
  end

  defp options(workers, seed) do
    if full?() do
      [
        name: "full",
        seed: seed,
        workers: workers,
        tickets: workers * 12,
        epics: 4,
        ticks: 120,
        report_dir: "sim/reports"
      ]
    else
      [seed: seed, workers: workers, tickets: workers * 4, epics: 2, ticks: 24]
    end
  end

  for workers <- @worker_counts do
    test "#{workers} workers: every hypothesis holds over the whole history" do
      workers = unquote(workers)

      if wanted?(workers) do
        for seed <- seeds() do
          result = Sim.run(options(workers, seed))
          assert result.violations == [], Report.text(result)
          assert result.stats.workloads > 0
          assert Enum.all?(result.hypotheses, & &1.held)
        end
      end
    end
  end

  test "a run reports its seed, in text and in JSON, without the date" do
    dir = Path.join(System.tmp_dir!(), "sim-report-#{System.unique_integer([:positive])}")
    on_exit(fn -> File.rm_rf(dir) end)

    result = Sim.run(seed: 42, workers: 2, tickets: 4, epics: 1, ticks: 12, report_dir: dir)

    json = Jason.decode!(File.read!(Path.join(dir, "run-seed42-w2.json")))
    text = File.read!(Path.join(dir, "run-seed42-w2.txt"))

    assert json["seed"] == 42
    assert json["workers"] == 2
    assert length(json["hypotheses"]) == 7
    assert text =~ "seed 42"
    assert text =~ "HEPH_SIM_SEED=42"
    assert result.violations == []
  end

  describe "the plan of a run repeats" do
    test "a choice is a pure function of the seed and its label" do
      assert Rng.int(5, {:fate, 1, 2}, 1000) == Rng.int(5, {:fate, 1, 2}, 1000)
      refute Enum.all?(1..50, &(Rng.int(5, {:x, &1}, 1000) == Rng.int(6, {:x, &1}, 1000)))
      assert Rng.shuffle(3, :a, Enum.to_list(1..9)) == Rng.shuffle(3, :a, Enum.to_list(1..9))
    end

    test "the code host fails the same calls for the same seed, and others for another" do
      faults = fn seed ->
        {:ok, pid} = GitHub.start_link(seed: seed, fault_percent: 30)

        for n <- 1..60,
            do: GitHub.call(:open_change, ["sim/repo", "branch-#{n}", "main", "t", "b"])

        faults = GitHub.truth().faults
        Agent.stop(pid)
        faults
      end

      assert faults.(11) == faults.(11)
      assert faults.(11) != faults.(12)
      assert length(faults.(11)) > 5
    end
  end

  # Found by the simulation and left open: see docs/simulation.md. Run with
  # `mix test --only known_defect`. It fails until the control plane answers a pull request that
  # a person merged before the control plane had recorded that it was opened.
  @tag :known_defect
  test "a pull request merged before its opening was recorded is still recorded, and its run ends" do
    result =
      Sim.run(
        seed: 5,
        workers: 2,
        tickets: 10,
        epics: 3,
        ticks: 40,
        merge_unrecorded: true
      )

    assert result.violations == [], Report.text(result)
  end
end
