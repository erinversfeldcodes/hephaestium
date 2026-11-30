defmodule ControlPlane.LogExcerpt do
  @moduledoc """
  What of a job's log a revision is told, within a bound.

  A log that fits is quoted whole. A longer one gives its room first to what the test runner
  itself said failed: the report of each failing test and the runner's summary. Only what
  room is left goes to other lines that merely use words such as "error" or "failed", which
  passing tests print in plenty, and the few lines around each. A log with neither is cut to
  its tail.
  """

  @context_before 1
  @context_after 3
  @failing ~r/(^|\s)\d+\) |\*\* \(|\bFAIL(ED|URES?)?\b|\bfail(ed|ure|ures)\b|\berror\b|\bpanicked\b|exit code [1-9]|##\[error\]/i

  # The code host stamps every line of a log, and marks the ones it takes for errors.
  @stamp ~r/\A(\d{4}-\d\d-\d\dT[\d:.]+Z )?(##\[error\])?/

  # Where a report of one failing test begins: ExUnit's numbered report, Rust's captured
  # output of a test, and Elm's failing test.
  @exunit ~r/\A\s*\d+\) (test|doctest|property) /
  @rust ~r/\A---- .+ stdout ----/
  @elm ~r/\A✗ /u

  @summary ~r/\A\s*(\d+ (doctests?, |properties, )?(\d+ )?tests?, \d+ failures?|test result: FAILED|TEST RUN FAILED|Failed:\s+\d+)/

  # A report longer than this is a dump, and the next failing test's report is worth more
  # than the rest of it.
  @report_lines 40

  @separator "\n[...]\n"

  @doc "The excerpt of `text`, of at most `bytes` bytes."
  @spec cut(String.t(), non_neg_integer()) :: String.t()
  def cut(text, bytes) when byte_size(text) <= bytes, do: String.trim(text)

  def cut(text, bytes) do
    lines = text |> String.split("\n") |> Enum.with_index()
    bare = Map.new(lines, fn {line, index} -> {index, String.replace(line, @stamp, "")} end)

    summaries = for {line, index} <- lines, Regex.match?(@summary, bare[index]), do: line
    summary = summaries |> Enum.join("\n") |> tail(bytes)

    {reports, taken} = reports(lines, bare, bytes - byte_size(summary) - 1)
    first = [reports, summary] |> Enum.reject(&(&1 == "")) |> Enum.join("\n")

    case first do
      "" ->
        others(lines, MapSet.new(), bytes) || tail(text, bytes)

      _ ->
        left = bytes - byte_size(first) - byte_size(@separator)
        spoken = MapSet.union(taken, summary_lines(lines, bare))

        case left > 0 && others(lines, spoken, left) do
          rest when is_binary(rest) and rest != "" -> first <> @separator <> rest
          _ -> first
        end
    end
  end

  defp summary_lines(lines, bare),
    do:
      for({_, index} <- lines, Regex.match?(@summary, bare[index]), into: MapSet.new(), do: index)

  # The reports that fit, in the order the log gives them, each whole, and which lines they
  # took. The first is cut to fit rather than left out.
  defp reports(lines, bare, room) do
    all = Map.new(lines, fn {line, index} -> {index, line} end)

    starts =
      for {_, index} <- lines, kind = kind(bare[index]), kind != nil, do: {index, kind}

    {kept, taken, _left} =
      Enum.reduce_while(starts, {[], MapSet.new(), room}, fn {start, kind}, {kept, taken, left} ->
        indexes = report(bare, start, kind)
        block = Enum.map_join(indexes, "\n", &all[&1])

        cond do
          MapSet.member?(taken, start) ->
            {:cont, {kept, taken, left}}

          byte_size(block) + 1 <= left ->
            {:cont, {[block | kept], Enum.into(indexes, taken), left - byte_size(block) - 1}}

          kept == [] and left > 0 ->
            {:halt, {[head(block, left)], Enum.into(indexes, taken), 0}}

          true ->
            {:halt, {kept, taken, left}}
        end
      end)

    {kept |> Enum.reverse() |> Enum.join("\n"), taken}
  end

  defp kind(line) do
    cond do
      Regex.match?(@exunit, line) -> :exunit
      Regex.match?(@rust, line) -> :rust
      Regex.match?(@elm, line) -> :elm
      true -> nil
    end
  end

  # The indexes of the report that begins at `start`. A report has blank lines inside it, so
  # it ends at the first line that is plainly something else, and trailing blank lines are
  # not part of it.
  defp report(bare, start, kind) do
    body =
      (start + 1)..(start + @report_lines - 1)
      |> Enum.take_while(&(Map.has_key?(bare, &1) and not ends?(kind, bare[&1])))

    [start | body]
    |> Enum.reverse()
    |> Enum.drop_while(&(String.trim(bare[&1]) == ""))
    |> Enum.reverse()
  end

  # ExUnit and Elm indent what belongs to a report; Rust does not, and ends a test's output
  # where the next begins or the list of failures does.
  defp ends?(:exunit, line),
    do: String.trim(line) != "" and not String.starts_with?(line, "     ")

  defp ends?(:elm, line),
    do: String.trim(line) != "" and not String.starts_with?(line, "    ")

  defp ends?(:rust, line),
    do: Regex.match?(@rust, line) or Regex.match?(~r/\A(failures:|test result:)/, line)

  # The lines that only use the words of failure, and those around them, the last that fit.
  # Nil when the log has none.
  defp others(lines, spoken, bytes) do
    keep =
      lines
      |> Enum.filter(fn {line, index} ->
        not MapSet.member?(spoken, index) and Regex.match?(@failing, line)
      end)
      |> Enum.flat_map(fn {_, index} ->
        Range.to_list((index - @context_before)..(index + @context_after))
      end)
      |> MapSet.new()
      |> MapSet.difference(spoken)

    case for {line, index} <- lines, MapSet.member?(keep, index), do: line do
      [] -> nil
      selected -> selected |> Enum.join("\n") |> tail(bytes)
    end
  end

  # The first `bytes` of the text, to the end of a line.
  defp head(text, bytes) when byte_size(text) <= bytes, do: text

  defp head(text, bytes) do
    chunk = binary_part(text, 0, bytes)

    case chunk |> String.split("\n") |> Enum.drop(-1) do
      [] -> String.replace(chunk, ~r/[^[:print:]\n]\z/u, "")
      whole -> Enum.join(whole, "\n")
    end
  end

  # The last `bytes` of the text, from the start of a line.
  defp tail(_text, bytes) when bytes <= 0, do: ""
  defp tail(text, bytes) when byte_size(text) <= bytes, do: String.trim(text)

  defp tail(text, bytes) do
    chunk = binary_part(text, byte_size(text) - bytes, bytes)

    case :binary.split(chunk, "\n") do
      [_partial, rest] -> String.trim(rest)
      [whole] -> String.trim(whole)
    end
  end
end
