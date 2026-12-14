defmodule ControlPlane.StalledConfigTest do
  @moduledoc """
  How long a ticket may wait with nothing happening before it is stalled is read from the
  environment; a value that is not understood stops the control plane starting and names the
  variable, instead of being left out as though it had not been set.
  """

  use ExUnit.Case, async: false

  @runtime Path.expand("../../config/runtime.exs", __DIR__)
  @name "HEPH_STALLED_MINUTES"

  defp settle(value) do
    previous = System.get_env(@name)

    try do
      if value, do: System.put_env(@name, value), else: System.delete_env(@name)

      Config.Reader.read!(@runtime, env: :test, target: :host)
      |> get_in([:control_plane, :stalled])
    after
      if previous, do: System.put_env(@name, previous), else: System.delete_env(@name)
    end
  end

  test "with nothing set it is not configured, so the code's own default applies" do
    assert settle(nil) == nil
    assert settle("") == nil
  end

  test "the minutes are read, at each end of what is allowed" do
    for minutes <- [1, 60, 10080] do
      assert settle(Integer.to_string(minutes)) == [after_minutes: minutes]
    end
  end

  test "a value that is not a whole number in range is refused, naming the variable" do
    for value <- ["0", "-3", "hour", "1.5", "60m", "10081"] do
      assert_raise RuntimeError, ~r/#{@name}/, fn -> settle(value) end
    end
  end
end
