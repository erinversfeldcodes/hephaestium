defmodule ControlPlane.Sim.AuditTest do
  @moduledoc """
  Each check of the audit is shown to fail when its fault is planted, by running the simulation
  against a deliberately broken variant of the control plane (or of how it is used) and reading
  the audit. A check that has never failed proves nothing: an audit that is silent on a broken
  system is the worst result a simulation can give.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.Sim
  alias ControlPlane.Sim.{Audit, Plants, Report}

  @moduletag :sim
  @moduletag timeout: 600_000

  # The plant, the hypothesis whose check must fail for it, and why that check is the matching one.
  @plants [
    epic_index_removed: :one_delivery_per_epic,
    lease_expiry_skipped: :no_lease_past_expiry,
    branch_rule_bypassed: :no_ticket_with_two_live_runs,
    recording_skipped: :merges_recorded_once,
    notice_unclaimed: :red_main_answered_once,
    red_main_ignored: :red_main_answered_once,
    spend_written_twice: :spend_counted_once,
    settle_skipped: :no_lost_workload
  ]

  # The plan of a run is fixed by its seed; whether a given seed happens to exercise a given plant
  # (a worker that pushes, a merge that turns main red) is read from the result, so a plant is tried
  # on the next seed when the first did not meet its fault.
  @seeds [2, 5, 1, 4]

  defp run(plant, seed),
    do:
      Sim.run(
        seed: seed,
        workers: 4,
        tickets: 14,
        epics: 2,
        ticks: 30,
        plants: [plant],
        max_drain: 10
      )

  defp caught_by(plant, hypothesis) do
    Enum.find_value(@seeds, fn seed ->
      result = run(plant, seed)
      found = for v <- result.violations, v.hypothesis == hypothesis, do: v
      if found != [], do: {seed, result}
    end)
  end

  test "every hypothesis of the audit has a plant that it fails on" do
    planted_for = @plants |> Keyword.values() |> Enum.uniq() |> Enum.sort()
    stated = Audit.hypotheses() |> Keyword.keys() |> Enum.sort()

    assert planted_for == stated
    assert Enum.sort(Keyword.keys(@plants)) == Enum.sort(Plants.all())
  end

  for {plant, hypothesis} <- @plants do
    test "#{plant}: the check #{hypothesis} fails" do
      plant = unquote(plant)
      hypothesis = unquote(hypothesis)

      case caught_by(plant, hypothesis) do
        {_seed, result} ->
          held = for h <- result.hypotheses, h.id == hypothesis, do: h.held
          assert held == [false], Report.text(result)

        nil ->
          flunk(
            "the audit did not fail #{hypothesis} with #{plant} planted, on seeds #{inspect(@seeds)}"
          )
      end
    end
  end

  test "the same runs with nothing planted are clean, so the failures above are the plants" do
    for seed <- [2, 5] do
      result = Sim.run(seed: seed, workers: 4, tickets: 14, epics: 2, ticks: 30, max_drain: 10)
      assert result.violations == [], Report.text(result)
    end
  end

  test "a plant is taken out again: the index is back and no trigger is left" do
    Sim.run(
      seed: 2,
      workers: 2,
      tickets: 4,
      epics: 1,
      ticks: 10,
      plants: [:epic_index_removed, :lease_expiry_skipped]
    )

    {index, triggers} =
      Ecto.Adapters.SQL.Sandbox.unboxed_run(ControlPlane.Repo, fn ->
        %{rows: [[index]]} =
          ControlPlane.Repo.query!(
            "SELECT count(*) FROM pg_indexes WHERE indexname = 'workloads_one_delivery_per_epic'"
          )

        %{rows: [[triggers]]} =
          ControlPlane.Repo.query!(
            "SELECT count(*) FROM pg_trigger WHERE tgname = 'sim_keep_lapsed_leases'"
          )

        {index, triggers}
      end)

    assert index == 1
    assert triggers == 0
  end
end
