defmodule ControlPlane.ClockTest do
  @moduledoc "How far back a window reaches, and a stored time as an instant."

  use ExUnit.Case, async: true

  alias ControlPlane.Clock

  @now ~U[2026-12-05 12:00:00.000000Z]

  test "a window of days begins that many whole days before the instant" do
    assert Clock.days_ago(@now, 1) == ~U[2026-12-04 12:00:00.000000Z]
    assert Clock.days_ago(@now, 14) == ~U[2026-11-21 12:00:00.000000Z]
    assert Clock.days_ago(@now, 0) == @now
  end

  test "a window of hours begins that many whole hours before the instant" do
    assert Clock.hours_ago(@now, 1) == ~U[2026-12-05 11:00:00.000000Z]
    assert Clock.hours_ago(@now, 36) == ~U[2026-12-04 00:00:00.000000Z]
  end

  test "a time without a zone is read as UTC, and one with a zone is left as it is" do
    assert Clock.utc(~N[2026-12-05 12:00:00.000000]) == @now
    assert Clock.utc(@now) == @now
  end
end
