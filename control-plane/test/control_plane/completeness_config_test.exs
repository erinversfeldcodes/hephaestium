defmodule ControlPlane.CompletenessConfigTest do
  @moduledoc """
  How often a merged ticket is judged again, and how many times, are read from the environment;
  a value that is not understood stops the control plane starting and names the variable, instead
  of being left out as though it had not been set.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)
  @names ["HEPH_COMPLETENESS_INTERVAL_HOURS", "HEPH_COMPLETENESS_RECHECKS"]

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

  test "with nothing set neither is configured, so the code's own defaults apply" do
    settings = settle([])

    refute Keyword.has_key?(settings, :completeness_interval_hours)
    refute Keyword.has_key?(settings, :completeness_rechecks)
  end

  test "an empty value is no value" do
    settings =
      settle([{"HEPH_COMPLETENESS_INTERVAL_HOURS", ""}, {"HEPH_COMPLETENESS_RECHECKS", ""}])

    refute Keyword.has_key?(settings, :completeness_interval_hours)
    refute Keyword.has_key?(settings, :completeness_rechecks)
  end

  test "the hours and the rechecks are read, at each end of what is allowed" do
    for {hours, rechecks} <- [{1, 0}, {24, 7}, {8760, 100}] do
      settings =
        settle([
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", Integer.to_string(hours)},
          {"HEPH_COMPLETENESS_RECHECKS", Integer.to_string(rechecks)}
        ])

      assert settings[:completeness_interval_hours] == hours
      assert settings[:completeness_rechecks] == rechecks
    end
  end

  test "a value that is not a whole number in range is refused, naming the variable" do
    for {name, value} <- [
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "0"},
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "-3"},
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "daily"},
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "1.5"},
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "24h"},
          {"HEPH_COMPLETENESS_INTERVAL_HOURS", "8761"},
          {"HEPH_COMPLETENESS_RECHECKS", "-1"},
          {"HEPH_COMPLETENESS_RECHECKS", "often"},
          {"HEPH_COMPLETENESS_RECHECKS", "2.5"},
          {"HEPH_COMPLETENESS_RECHECKS", "101"}
        ] do
      assert_raise RuntimeError, ~r/#{name}/, fn -> settle([{name, value}]) end
    end
  end
end
