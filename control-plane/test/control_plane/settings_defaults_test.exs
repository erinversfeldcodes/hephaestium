defmodule ControlPlane.SettingsDefaultsTest do
  @moduledoc """
  The default of each setting in `deploy/settings.txt`, the one list of them, is the default the
  code applies. A default is typed in the code, the list, the README and the runbook; the list is
  the one a script and a check read, so it is the one held to the code.
  """

  use ExUnit.Case, async: true

  alias ControlPlane.{Calibration, CalibrationRepeats, ExecutorLink, Prepush, Slo}

  @settings Path.expand("../../../deploy/settings.txt", __DIR__)
  @lib Path.expand("../../lib/control_plane", __DIR__)

  # name => default, for each row that has one.
  defp defaults do
    for line <- File.stream!(@settings) |> Enum.map(&String.trim/1),
        line != "" and not String.starts_with?(line, "#"),
        [name, _class, _kind, default | _] = String.split(line, "|") |> Enum.map(&String.trim/1),
        default != "none",
        into: %{},
        do: {name, default}
  end

  defp number(text) do
    {value, ""} = if String.contains?(text, "."), do: Float.parse(text), else: Integer.parse(text)
    value
  end

  # The value the source holds after `pattern`, where the pattern has one capture.
  defp source(file, pattern) do
    [_, value] = Regex.run(pattern, File.read!(Path.join(@lib, file)))
    value |> String.replace("_", "") |> number()
  end

  test "the list holds a default for each setting this test knows" do
    assert map_size(defaults()) > 10
  end

  test "the calibration threshold and sample" do
    thresholds = Calibration.thresholds()

    assert number(defaults()["HEPH_CALIBRATION_MIN_AGREEMENT"]) == thresholds.min_agreement
    assert number(defaults()["HEPH_CALIBRATION_MIN_SAMPLE"]) == thresholds.min_sample
  end

  test "the repeats of a judgement made on purpose, and the subjects of one run" do
    limits = CalibrationRepeats.limits()

    assert number(defaults()["HEPH_CALIBRATION_REPEAT_EXTRA"]) == limits.extra
    assert number(defaults()["HEPH_CALIBRATION_REPEAT_SUBJECTS"]) == limits.subjects
  end

  test "the hours between judgements of a merged ticket and how many times it is judged again" do
    assert number(defaults()["HEPH_COMPLETENESS_INTERVAL_HOURS"]) ==
             source("evaluations.ex", ~r/:completeness_interval_hours, (\d+)\)/)

    assert number(defaults()["HEPH_COMPLETENESS_RECHECKS"]) ==
             source("evaluations.ex", ~r/:completeness_rechecks, (\d+)\)/)
  end

  test "the rounds a run reads its own change" do
    assert number(defaults()["HEPH_PREPUSH_ROUNDS"]) == Prepush.rounds()
  end

  test "the lease and the wait of a claim" do
    assert number(defaults()["HEPH_LEASE_SECONDS"]) == ExecutorLink.config(:lease_seconds)

    assert number(defaults()["HEPH_CLAIM_WAIT_SECONDS"]) * 1000 ==
             ExecutorLink.config(:claim_wait_ms)
  end

  test "the objectives of the service levels" do
    listed =
      for pair <- String.split(defaults()["HEPH_SLO_OBJECTIVES"], ","),
          [key, value] = String.split(pair, "="),
          into: %{},
          do: {String.to_atom(key), number(value)}

    assert listed == Slo.defaults()
  end

  test "the defaults the code holds as a constant" do
    assert number(defaults()["HEPH_WORKLOAD_TIMEOUT"]) ==
             source("intake.ex", ~r/@default_timeout_seconds ([\d_]+)/)

    # The test configuration raises the multiplier, so the constant is read and not the function.
    assert number(defaults()["HEPH_OPEN_LIMIT_MULTIPLIER"]) ==
             source("scheduling.ex", ~r/@multiplier ([\d._]+)/)

    assert number(defaults()["HEPH_MIN_FREE_MB"]) ==
             source("disk.ex", ~r/@default_min_free_mb ([\d_]+)/)

    assert number(defaults()["HEPH_WORKSPACE_KEEP_HOURS"]) ==
             source("workspaces.ex", ~r/@default_keep_hours ([\d_]+)/)

    assert number(defaults()["HEPH_STALLED_MINUTES"]) ==
             source("stalled.ex", ~r/@default_minutes ([\d_]+)/)
  end

  test "the slots a worker is counted at before a soak has passed" do
    runtime = File.read!(Path.expand("../../config/runtime.exs", __DIR__))

    assert [_, proven] =
             Regex.run(~r/config\(:control_plane, :parallelism, proven: (\d+)\)/, runtime)

    assert number(defaults()["HEPH_PROVEN_SLOTS"]) == number(proven)
  end
end
