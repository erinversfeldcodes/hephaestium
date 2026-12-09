defmodule ControlPlane.PathOverlap do
  @moduledoc """
  Whether two tickets' lists of the paths they may change could share a file, so that the control
  plane does not run both at once. The one home of that rule; the pairs it accepts and refuses are
  listed in `cases/paths/overlap.txt`, which its tests read.

  The rule errs toward refusing, as the one it is taken from does: two patterns are shown apart
  only when a part they both have in the same place, reading from the start, proves that no file
  matches both. What cannot be proved apart overlaps.

  A pattern is read part by part, split at `/`, without regard to case (the repository may be
  worked on a file system that has none):

    * two parts that are plain names and differ prove the patterns apart;
    * a part with `*` or `?` and another part prove them apart only when what comes before the
      first wildcard of either is not the start of the other (`src/b*` and `src/auth/**`), so
      `src/a*` and `src/auth/**` overlap while `src/auth/**` and `src/authz/**` do not;
    * a part with `*` that is not proved apart ends the reading as an overlap, because a star is
      taken to cross a `/` as it does in the rule this is taken from, even where the matcher
      the executor holds a change to does not let it;
    * a part that is `**`, one that is empty, `.` or `..`, or one that has a backslash or a control
      character ends the reading as an overlap: nothing after it is read, and a pattern that is
      not one is never shown apart from anything;
    * a pattern that comes to its end first is a name that is the start of the other, which may be
      the directory the other is in, and overlaps.
  """

  @doc "Whether the two patterns could match one file. A pattern that is not text overlaps every other."
  @spec overlap?(term(), term()) :: boolean()
  def overlap?(a, b) when is_binary(a) and is_binary(b),
    do: parts(split(a), split(b))

  def overlap?(_, _), do: true

  @doc """
  The first pair, one pattern of each list, that overlap, as `{from_the_first, from_the_second}`, or
  nil when none does. A list with no patterns is a ticket that names none, and collides with
  nothing.
  """
  @spec collision([String.t()], [String.t()]) :: {String.t(), String.t()} | nil
  def collision(mine, theirs) do
    Enum.find_value(mine, fn a ->
      Enum.find_value(theirs, fn b -> if overlap?(a, b), do: {a, b} end)
    end)
  end

  defp split(pattern), do: pattern |> String.downcase() |> String.split("/")

  defp parts([], _), do: true
  defp parts(_, []), do: true

  defp parts([a | rest_a], [b | rest_b]) do
    cond do
      unreadable?(a) or unreadable?(b) -> true
      a == "**" or b == "**" -> true
      true -> part(a, b, rest_a, rest_b)
    end
  end

  # A part that is a name on both sides says the patterns apart where the names differ. A wildcard
  # says it only by what comes before it.
  defp part(a, b, rest_a, rest_b) do
    cond do
      not wild?(a) and not wild?(b) ->
        a == b and parts(rest_a, rest_b)

      not begin_alike?(a, b) ->
        false

      String.contains?(a, "*") or String.contains?(b, "*") ->
        true

      true ->
        parts(rest_a, rest_b)
    end
  end

  defp wild?(part), do: String.contains?(part, ["*", "?"])

  # What comes before a part's first wildcard, or the whole part when it has none.
  defp literal_start(part), do: part |> String.split(["*", "?"], parts: 2) |> hd()

  defp begin_alike?(a, b) do
    {x, y} = {literal_start(a), literal_start(b)}
    String.starts_with?(x, y) or String.starts_with?(y, x)
  end

  # A part that is not one a pattern can have: it ends the reading with the patterns not shown apart.
  defp unreadable?(part),
    do:
      part in ["", ".", ".."] or String.contains?(part, "\\") or
        String.match?(part, ~r/[\x00-\x1f\x7f]/)
end
