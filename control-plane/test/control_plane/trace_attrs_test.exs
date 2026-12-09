defmodule ControlPlane.Trace.AttrsTest do
  @moduledoc """
  What the spans of a trace are built from: an attribute kept only where it says something, and
  a time written as text. Dollars in a sentence are written here too, with two decimals.
  """

  use ExUnit.Case, async: true

  alias ControlPlane.{Amounts, Trace.Attrs}

  test "an attribute is kept only where its value says something" do
    assert Attrs.put_present(%{}, "k", "v") == %{"k" => "v"}
    assert Attrs.put_present(%{}, "k", 0) == %{"k" => 0}
    assert Attrs.put_present(%{}, "k", false) == %{"k" => false}
    assert Attrs.put_present(%{"a" => 1}, "k", nil) == %{"a" => 1}
    assert Attrs.put_present(%{}, "k", "") == %{}
    assert Attrs.put_present(%{}, "k", []) == %{}
  end

  test "a time is read from ISO 8601 text, and is nothing for anything else" do
    assert Attrs.time("2026-12-05T12:00:00Z") == ~U[2026-12-05 12:00:00Z]
    assert Attrs.time("2026-12-05T14:00:00+02:00") == ~U[2026-12-05 12:00:00Z]
    assert Attrs.time("yesterday") == nil
    assert Attrs.time("") == nil
    assert Attrs.time(nil) == nil
    assert Attrs.time(1_765_000_000) == nil
  end

  test "dollars in a sentence have two decimals, whatever kind of number they came as" do
    assert Amounts.dollars(2) == "2.00"
    assert Amounts.dollars(0.5) == "0.50"
    assert Amounts.dollars(12.346) == "12.35"
  end
end
