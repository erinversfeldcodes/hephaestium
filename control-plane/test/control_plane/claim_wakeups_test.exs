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

  test "a waiting claim looks again after a time that is random between half the poll and all of it" do
    waits = for _ <- 1..200, do: ClaimWakeups.jittered(1_000)

    assert Enum.all?(waits, &(&1 >= 500 and &1 <= 1_000))
    assert length(Enum.uniq(waits)) > 1, "the wait is the same every time"
  end
end
