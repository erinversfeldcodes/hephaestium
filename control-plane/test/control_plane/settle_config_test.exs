defmodule ControlPlane.SettleConfigTest do
  @moduledoc """
  The counts of revisions and re-runs, and the hosts a page may be fetched from, are read when the
  control plane starts, and a value that is not understood stops it with the variable's name
  instead of crashing without one or being taken as it is.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)
  @names ["HEPH_REVISIONS", "HEPH_RERUNS", "HEPH_FETCH_DOMAINS", "HEPH_SEARCH"]

  defp config(environment) do
    previous = for name <- @names, do: {name, System.get_env(name)}

    try do
      for name <- @names, do: System.delete_env(name)
      for {name, value} <- environment, do: System.put_env(name, value)
      Config.Reader.read!(@runtime, env: :test, target: :host)
    after
      for {name, value} <- previous do
        if value, do: System.put_env(name, value), else: System.delete_env(name)
      end
    end
  end

  test "counts are read, and zero is a count" do
    settings =
      config([{"HEPH_REVISIONS", "3"}, {"HEPH_RERUNS", "0"}])
      |> get_in([:control_plane, :settle])

    assert settings[:revisions] == 3
    assert settings[:reruns] == 0
  end

  test "a count that is not a whole number of at least zero is refused, naming the variable" do
    for {name, value} <- [
          {"HEPH_REVISIONS", "many"},
          {"HEPH_REVISIONS", "-1"},
          {"HEPH_RERUNS", "1.5"},
          {"HEPH_RERUNS", "-2"}
        ] do
      assert_raise RuntimeError, ~r/#{name}/, fn -> config([{name, value}]) end
    end
  end

  test "hosts are read" do
    reach =
      config([{"HEPH_FETCH_DOMAINS", "docs.rs, hexdocs.pm"}])
      |> get_in([:control_plane, :reach])

    assert reach[:fetch_domains] == ["docs.rs", "hexdocs.pm"]
  end

  test "a host that is an address or a path is refused, naming the variable" do
    for value <- ["https://docs.rs", "docs.rs/crates", "docs rs"] do
      assert_raise RuntimeError, ~r/HEPH_FETCH_DOMAINS/, fn ->
        config([{"HEPH_FETCH_DOMAINS", value}])
      end
    end
  end
end
