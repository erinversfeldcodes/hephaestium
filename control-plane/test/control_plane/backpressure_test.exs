defmodule ControlPlane.BackpressureTest do
  @moduledoc """
  While the database is struggling nothing new is taken on: intake starts nothing and a claim
  is turned away, for a delay that grows each time and ends as soon as a pass succeeds.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.Backpressure

  @trouble %DBConnection.ConnectionError{message: "connection not available"}

  setup do
    Backpressure.succeeded()
    on_exit(fn -> Backpressure.succeeded() end)
  end

  defp postgres(code), do: %Postgrex.Error{postgres: %{code: code}}

  test "a database that cannot be had or that cancels for time is trouble; a bad row is not" do
    assert Backpressure.database_trouble?(@trouble)
    assert Backpressure.database_trouble?(postgres(:query_canceled))
    assert Backpressure.database_trouble?(postgres(:too_many_connections))
    refute Backpressure.database_trouble?(postgres(:unique_violation))
    refute Backpressure.database_trouble?(%ArgumentError{message: "a bug"})
  end

  test "the delay grows with each failure, to a limit, and one success ends it" do
    assert Backpressure.wait_seconds(1_000) == 0

    Backpressure.failed(@trouble, 1_000)
    assert Backpressure.wait_seconds(1_000) == 30

    Backpressure.failed(@trouble, 1_000)
    assert Backpressure.wait_seconds(1_000) == 60

    for _ <- 1..10, do: Backpressure.failed(@trouble, 1_000)
    assert Backpressure.wait_seconds(1_000) == 600

    assert Backpressure.wait_seconds(1_700) == 0, "the wait runs out by itself"

    Backpressure.succeeded()
    assert Backpressure.wait_seconds(1_000) == 0
    Backpressure.failed(@trouble, 1_000)
    assert Backpressure.wait_seconds(1_000) == 30, "and the delay starts again from the least"
  end

  test "nothing is held back, by the real clock, when nothing has failed" do
    # The monotonic clock may well be negative, so "no wait" cannot be a time to compare with.
    assert Backpressure.wait_seconds() == 0
  end

  test "another kind of error slows nothing" do
    Backpressure.failed(%ArgumentError{message: "a bug"}, 1_000)
    assert Backpressure.wait_seconds(1_000) == 0
  end

  test "work that meets database trouble is counted, and the error still raises" do
    assert_raise DBConnection.ConnectionError, fn ->
      Backpressure.watch(fn -> raise @trouble end)
    end

    assert Backpressure.wait_seconds() > 0
  end

  test "intake starts nothing while the database is struggling" do
    Backpressure.failed(@trouble)

    # No tracker is stood in and no database is checked out: asking either would fail here.
    assert ControlPlane.Intake.run("erinversfeldcodes/gazebolang") == []
  end

  # An approval usually arrives by webhook, which looks at the one ticket.
  test "a ticket a webhook names starts nothing while the database is struggling" do
    Backpressure.failed(@trouble)

    assert ControlPlane.Intake.ticket("erinversfeldcodes/gazebolang", 12) ==
             {:skipped, :database_struggling}
  end
end
