defmodule ControlPlane.OtelConfigTest do
  @moduledoc """
  Spans go nowhere unless a person sets `HEPH_OTEL_ENDPOINT`, and the setting is checked when the
  control plane starts, so a mistyped address is not found out by spans that never arrive.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)

  defp otel(environment) do
    previous = System.get_env("HEPH_OTEL_ENDPOINT")

    try do
      System.delete_env("HEPH_OTEL_ENDPOINT")
      for {name, value} <- environment, do: System.put_env(name, value)

      @runtime
      |> Config.Reader.read!(env: :test, target: :host)
      |> get_in([:control_plane, :otel])
    after
      if previous,
        do: System.put_env("HEPH_OTEL_ENDPOINT", previous),
        else: System.delete_env("HEPH_OTEL_ENDPOINT")
    end
  end

  test "with none set nothing is configured, so nothing is exported" do
    assert otel([]) == nil
    assert otel([{"HEPH_OTEL_ENDPOINT", "  "}]) == nil
  end

  test "an http or https address is the endpoint, without a trailing slash" do
    assert otel([{"HEPH_OTEL_ENDPOINT", " https://collector.example:4318/ "}])[:endpoint] ==
             "https://collector.example:4318"

    assert otel([{"HEPH_OTEL_ENDPOINT", "http://localhost:4318"}])[:endpoint] ==
             "http://localhost:4318"
  end

  test "anything else stops the start, naming the setting" do
    for bad <- ["collector.example:4318", "ftp://collector.example", "https://", "not a url"] do
      assert_raise RuntimeError, ~r/HEPH_OTEL_ENDPOINT/, fn ->
        otel([{"HEPH_OTEL_ENDPOINT", bad}])
      end
    end
  end
end
