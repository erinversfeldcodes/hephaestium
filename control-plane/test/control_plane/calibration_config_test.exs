defmodule ControlPlane.CalibrationConfigTest do
  @moduledoc """
  The settings that hold a judge below its threshold to be advisory are off unless a person sets
  them, and a value that is not understood stops the control plane starting instead of being
  guessed at.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)
  @names [
    "HEPH_CALIBRATION_GATE",
    "HEPH_CALIBRATION_MIN_AGREEMENT",
    "HEPH_CALIBRATION_MIN_SAMPLE",
    "HEPH_CALIBRATION_REPEATS",
    "HEPH_CALIBRATION_REPEAT_EXTRA",
    "HEPH_CALIBRATION_REPEAT_SUBJECTS"
  ]

  defp settle(environment) do
    previous = for name <- @names, do: {name, System.get_env(name)}

    try do
      for name <- @names, do: System.delete_env(name)
      for {name, value} <- environment, do: System.put_env(name, value)

      Config.Reader.read!(@runtime, env: :test, target: :host)
      |> get_in([:control_plane, :settle]) || []
    after
      for {name, value} <- previous do
        if value, do: System.put_env(name, value), else: System.delete_env(name)
      end
    end
  end

  test "with nothing set there is no gate and no threshold of its own" do
    settings = settle([])

    for key <- [
          :calibration_gate,
          :calibration_min_agreement,
          :calibration_min_sample,
          :calibration_repeats,
          :calibration_repeat_extra,
          :calibration_repeat_subjects
        ],
        do: refute(Keyword.has_key?(settings, key))
  end

  test "the repositories, the agreement and the sample are read" do
    settings =
      settle([
        {"HEPH_CALIBRATION_GATE", "o/a, o/b"},
        {"HEPH_CALIBRATION_MIN_AGREEMENT", "0.75"},
        {"HEPH_CALIBRATION_MIN_SAMPLE", "12"}
      ])

    assert settings[:calibration_gate] == ["o/a", "o/b"]
    assert settings[:calibration_min_agreement] == 0.75
    assert settings[:calibration_min_sample] == 12
  end

  test "a value that is not a share, or not a count, is refused" do
    for {name, value} <- [
          {"HEPH_CALIBRATION_MIN_AGREEMENT", "80%"},
          {"HEPH_CALIBRATION_MIN_AGREEMENT", "0"},
          {"HEPH_CALIBRATION_MIN_AGREEMENT", "1.5"},
          {"HEPH_CALIBRATION_MIN_SAMPLE", "0"},
          {"HEPH_CALIBRATION_MIN_SAMPLE", "many"}
        ] do
      assert_raise RuntimeError, ~r/#{name}/, fn -> settle([{name, value}]) end
    end
  end

  test "the repositories that are measured again on purpose, and how far, are read" do
    settings =
      settle([
        {"HEPH_CALIBRATION_REPEATS", "o/a, o/b"},
        {"HEPH_CALIBRATION_REPEAT_EXTRA", "3"},
        {"HEPH_CALIBRATION_REPEAT_SUBJECTS", "8"}
      ])

    assert settings[:calibration_repeats] == ["o/a", "o/b"]
    assert settings[:calibration_repeat_extra] == 3
    assert settings[:calibration_repeat_subjects] == 8
  end

  test "a number of repeats or subjects outside its bounds is refused" do
    for {name, value} <- [
          {"HEPH_CALIBRATION_REPEAT_EXTRA", "0"},
          {"HEPH_CALIBRATION_REPEAT_EXTRA", "6"},
          {"HEPH_CALIBRATION_REPEAT_EXTRA", "some"},
          {"HEPH_CALIBRATION_REPEAT_SUBJECTS", "0"},
          {"HEPH_CALIBRATION_REPEAT_SUBJECTS", "51"}
        ] do
      assert_raise RuntimeError, ~r/#{name}/, fn -> settle([{name, value}]) end
    end
  end
end
