defmodule ControlPlane.PathOverlapTest do
  use ExUnit.Case, async: true

  alias ControlPlane.PathOverlap

  @cases Path.expand("../../../cases/paths/overlap.txt", __DIR__)

  # The lines of the shared table: comments and empty lines are skipped, the rest are a pair, the
  # word for what the pair is, and why, separated by tabs.
  defp table do
    rows =
      @cases
      |> File.read!()
      |> String.split("\n")
      |> Enum.reject(&(&1 == "" or String.starts_with?(&1, "#")))
      |> Enum.map(&String.split(&1, "\t"))

    assert length(rows) > 30, "the table lists too few pairs to be the shared set"
    rows
  end

  test "every pair of the shared table is what the table says, whichever is asked first" do
    for [a, b, verdict, why] <- table() do
      expected = verdict == "overlap"

      assert PathOverlap.overlap?(a, b) == expected, "#{a} against #{b} (#{why})"
      assert PathOverlap.overlap?(b, a) == expected, "#{b} against #{a} (#{why})"
    end
  end

  test "the table has pairs of each kind it exists to hold" do
    verdicts = for [_, _, verdict, _] <- table(), do: verdict
    assert "overlap" in verdicts and "disjoint" in verdicts

    for {a, b} <- [
          {"src/auth/**", "src/authz/**"},
          {"src/a*", "src/auth/**"},
          {"src/*", "src/auth/login.rs"},
          {"SRC/Auth/**", "src/auth/x.rs"},
          {"src/auth", "src/auth/**"},
          {"**", "docs/index.md"}
        ] do
      assert Enum.any?(table(), fn [x, y | _] -> {x, y} == {a, b} end), "#{a} against #{b}"
    end
  end

  test "an empty pattern, or a pattern that is not text, is never proved apart from another" do
    for odd <- ["", nil, 7, :a] do
      assert PathOverlap.overlap?(odd, "src/auth/**")
      assert PathOverlap.overlap?("src/auth/**", odd)
    end
  end

  test "a control character is never proved apart" do
    assert PathOverlap.overlap?("src/a\u0000b", "src/x")
    assert PathOverlap.overlap?("src/x", "src/a\u0001b")
  end

  test "two lists collide where any pattern of one overlaps any of the other, and the first pair found is named" do
    assert PathOverlap.collision(["docs/**", "src/auth/**"], ["lib/**", "src/a*"]) ==
             {"src/auth/**", "src/a*"}

    assert PathOverlap.collision(["docs/**"], ["src/**", "lib/**"]) == nil
  end

  test "a list with no patterns collides with nothing and nothing collides with it" do
    assert PathOverlap.collision([], ["**"]) == nil
    assert PathOverlap.collision(["**"], []) == nil
    assert PathOverlap.collision([], []) == nil
  end
end
