defmodule ControlPlane.StatsTest do
  @moduledoc """
  The arithmetic of the figures: nothing to measure is nothing, never zero, and nothing rounds
  unless asked to.
  """

  use ExUnit.Case, async: true

  alias ControlPlane.Stats

  describe "ratio/2" do
    test "is the share of a whole" do
      assert Stats.ratio(1, 4) == 0.25
      assert Stats.ratio(0, 4) == 0.0
      assert Stats.ratio(4, 4) == 1.0
    end

    test "is nothing, not zero, where there is no whole" do
      assert Stats.ratio(0, 0) == nil
      assert Stats.ratio(3, 0) == nil
      assert Stats.ratio(3, 0.0) == nil
    end

    test "does not round" do
      assert Stats.ratio(1, 3) == 1 / 3
    end
  end

  describe "mean/1" do
    test "is the sum over the count" do
      assert Stats.mean([1, 2]) == 1.5
      assert Stats.mean([4]) == 4.0
      assert Stats.mean([0.5, 0.25, 0.25]) == 1 / 3
    end

    test "is nothing for no values" do
      assert Stats.mean([]) == nil
    end
  end

  describe "median/1" do
    test "is the middle value of an odd count, whatever the order" do
      assert Stats.median([9, 1, 5]) == 5.0
      assert Stats.median([7]) == 7.0
    end

    test "is the mean of the two middle values of an even count" do
      assert Stats.median([4, 1, 3, 2]) == 2.5
      assert Stats.median([1.0, 2.0]) == 1.5
    end

    test "is not dragged by an extreme" do
      assert Stats.median([1, 2, 1_000_000]) == 2.0
    end

    test "is nothing for no values, and does not round" do
      assert Stats.median([]) == nil
      assert Stats.median([0.1234567, 0.1234568]) == (0.1234567 + 0.1234568) / 2
    end
  end

  describe "round_to/2" do
    test "rounds to the places asked, as a float" do
      assert Stats.round_to(0.12345, 3) == 0.123
      assert Stats.round_to(0.12355, 3) == 0.124
      assert Stats.round_to(2, 1) == 2.0
    end

    test "leaves nothing as nothing" do
      assert Stats.round_to(nil, 3) == nil
    end
  end
end
