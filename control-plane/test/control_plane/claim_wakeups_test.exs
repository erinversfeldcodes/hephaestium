defmodule ControlPlane.ClaimWakeupsTest do
  use ExUnit.Case, async: false

  alias ControlPlane.ClaimWakeups

  test "a wait that nobody ends says it timed out" do
    assert ClaimWakeups.wait(10) == :timeout
  end

  test "a registered process is woken at once by a notice, and a second wait times out again" do
    ClaimWakeups.register()

    ClaimWakeups.notify()

    assert ClaimWakeups.wait(1_000) == :woken
    assert ClaimWakeups.wait(10) == :timeout
  end

  test "a process that has not registered is not told" do
    ClaimWakeups.notify()

    assert ClaimWakeups.wait(10) == :timeout
  end
end
