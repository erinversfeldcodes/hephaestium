defmodule ControlPlane.Aim do
  @moduledoc """
  A measurable aim a ticket may state, and the judgement of whether a pull request moved it.

  The aim is written in the ticket's text, under a heading `Aim`, as labelled lines:

      ## Aim

      - Figure: the preview's peak resident memory
      - Direction: down
      - Read from: check `E2E suite against preview`
      - Pattern: `Peak VmRSS: (?<figure>[0-9.,]+) kB`
      - Margin: 5000

  `Direction` is `down`, `up`, `at most N` or `at least N`. `Read from` is a check by name or a
  file of the repository by path. `Pattern` is a regular expression with a capture named
  `figure`; the last match in what the source printed is the figure. `Figure` (a name for the
  comment) and `Margin` (the least change that counts as a move, in the figure's unit) are
  optional. A ticket with no such heading has no aim and nothing is made up for it.

  The text is read from the workload's stored ticket, so the person who approved the ticket
  approved the aim. A heading that cannot be used is refused with what is wrong, and is never
  read as no aim.
  """

  @labels ["figure", "direction", "read from", "pattern", "margin"]
  @most_pattern 300
  @most_name 200

  @type direction :: :down | :up | {:at_most, float()} | {:at_least, float()}
  @type source :: {:check, String.t()} | {:file, String.t()}
  @type t :: %{
          figure: String.t() | nil,
          direction: direction(),
          source: source(),
          pattern: String.t(),
          margin: float()
        }
  @type reading :: {:ok, float()} | {:error, String.t()}
  @type result :: :moved | :did_not_move | :unreadable

  @doc "The heading the aim is written under."
  def heading, do: "Aim"

  @doc """
  The aim a ticket's text states: `{:ok, nil}` when it states none, `{:ok, aim}`, or
  `{:error, message}` saying what is wrong with it.
  """
  @spec parse(String.t() | nil) :: {:ok, nil | t()} | {:error, String.t()}
  def parse(body) when is_binary(body) do
    case sections(body) do
      [] -> {:ok, nil}
      [lines] -> lines |> labelled() |> build()
      [_, _ | _] -> {:error, "the ticket has the heading \"#{heading()}\" more than once"}
    end
  end

  def parse(_body), do: {:ok, nil}

  # The lines under each `Aim` heading, outside code fences, up to the next heading.
  defp sections(body) do
    {done, current, _fenced} =
      body
      |> String.split(~r/\r?\n/)
      |> Enum.reduce({[], nil, false}, &section_line/2)

    done |> close(current) |> Enum.reverse()
  end

  defp section_line(line, {done, current, fenced}) do
    cond do
      String.match?(line, ~r/\A\s*(```|~~~)/) ->
        {done, add(current, line), not fenced}

      fenced ->
        {done, add(current, line), fenced}

      String.match?(line, ~r/\A\s{0,3}\#{1,6}\s+aim\s*:?\s*\z/i) ->
        {close(done, current), [], fenced}

      String.match?(line, ~r/\A\s{0,3}\#{1,6}(\s|\z)/) ->
        {close(done, current), nil, fenced}

      true ->
        {done, add(current, line), fenced}
    end
  end

  defp add(nil, _line), do: nil
  defp add(lines, line), do: [line | lines]
  defp close(done, nil), do: done
  defp close(done, lines), do: [Enum.reverse(lines) | done]

  defp labelled(lines) do
    lines
    |> Enum.reject(&(String.trim(&1) == ""))
    |> Enum.reduce_while({:ok, %{}}, fn line, {:ok, found} ->
      case labelled_line(line) do
        {:ok, label, value} ->
          if Map.has_key?(found, label),
            do: {:halt, {:error, "\"#{label}\" is given twice under \"#{heading()}\""}},
            else: {:cont, {:ok, Map.put(found, label, value)}}

        :error ->
          {:halt,
           {:error,
            "the line #{inspect(String.trim(line))} under \"#{heading()}\" is not one of #{Enum.join(@labels, ", ")} written as `label: value`"}}
      end
    end)
  end

  defp labelled_line(line) do
    with [_, label, value] <-
           Regex.run(~r/\A\s*(?:[-*+]\s+)?([A-Za-z ]+?)\s*:\s*(.*?)\s*\z/, line),
         label = label |> String.downcase() |> String.replace(~r/\s+/, " "),
         true <- label in @labels do
      {:ok, label, unquoted(value)}
    else
      _ -> :error
    end
  end

  defp unquoted(value) do
    case Regex.run(~r/\A`(.+)`\z/, value) do
      [_, inner] -> inner
      _ -> value
    end
  end

  defp build({:error, _} = error), do: error

  defp build({:ok, found}) do
    with :ok <- required(found),
         {:ok, direction} <- direction(found["direction"]),
         {:ok, source} <- source(found["read from"]),
         {:ok, pattern} <- pattern(found["pattern"]),
         {:ok, margin} <- margin(found["margin"]),
         {:ok, figure} <- figure(found["figure"]) do
      {:ok,
       %{figure: figure, direction: direction, source: source, pattern: pattern, margin: margin}}
    end
  end

  defp required(found) do
    case Enum.filter(["direction", "read from", "pattern"], &(found[&1] in [nil, ""])) do
      [] -> :ok
      missing -> {:error, "the aim does not say #{Enum.join(missing, " or ")}"}
    end
  end

  defp direction(text) do
    case String.downcase(text) do
      "down" ->
        {:ok, :down}

      "up" ->
        {:ok, :up}

      "at most " <> number ->
        with {:ok, n} <- number(number, "the limit of \"at most\""), do: {:ok, {:at_most, n}}

      "at least " <> number ->
        with {:ok, n} <- number(number, "the limit of \"at least\""), do: {:ok, {:at_least, n}}

      other ->
        {:error,
         "the direction #{inspect(other)} is not down, up, at most N or at least N (N a number)"}
    end
  end

  defp source(text) do
    case Regex.run(~r/\A(check|file)\s+`?(.+?)`?\z/i, text) do
      [_, kind, name] when byte_size(name) <= @most_name ->
        case String.downcase(kind) do
          "check" -> {:ok, {:check, name}}
          "file" -> file(name)
        end

      _ ->
        {:error,
         "\"read from\" #{inspect(text)} is not `check <name of a check>` or `file <path in the repository>`"}
    end
  end

  defp file(path) do
    if String.starts_with?(path, "/") or ".." in Path.split(path),
      do: {:error, "the file #{inspect(path)} is not a path inside the repository"},
      else: {:ok, {:file, path}}
  end

  defp pattern(text) when byte_size(text) > @most_pattern,
    do: {:error, "the pattern is longer than #{@most_pattern} characters"}

  defp pattern(text) do
    case Regex.compile(text) do
      {:ok, regex} ->
        if "figure" in Regex.names(regex),
          do: {:ok, text},
          else: {:error, "the pattern has no capture named figure, as in `(?<figure>[0-9.]+)`"}

      {:error, {message, _}} ->
        {:error, "the pattern is not a regular expression: #{to_string(message)}"}
    end
  end

  defp margin(nil), do: {:ok, 0.0}

  defp margin(text) do
    case number(text, "the margin") do
      {:ok, n} when n >= 0 -> {:ok, n}
      {:ok, _} -> {:error, "the margin is below zero"}
      error -> error
    end
  end

  defp figure(nil), do: {:ok, nil}

  defp figure(text) when byte_size(text) <= @most_name, do: {:ok, text}
  defp figure(_text), do: {:error, "the figure's name is longer than #{@most_name} characters"}

  defp number(text, what) do
    case Float.parse(String.replace(String.trim(text), ",", "")) do
      {n, ""} -> {:ok, n}
      _ -> {:error, "#{what} #{inspect(text)} is not a number"}
    end
  end

  @doc """
  The figure a source printed: the last match of the pattern, as a number, or why there is none.
  """
  @spec read(String.t() | nil, t()) :: reading()
  def read(text, %{pattern: pattern}) when is_binary(text) do
    {:ok, regex} = Regex.compile(pattern)
    # The captures of a match come in the order of the names sorted.
    at = Enum.find_index(Enum.sort(Regex.names(regex)), &(&1 == "figure"))

    case regex |> Regex.scan(text, capture: :all_names) |> List.last() do
      nil -> {:error, "nothing it printed matches the pattern"}
      captured -> number(Enum.at(captured, at), "what the pattern captured")
    end
  end

  def read(_text, _aim), do: {:error, "there is nothing to read"}

  @doc """
  Whether the figure moved as the aim wants, and a sentence for the record. Each of `before` and
  `after` is `{:ok, number}` or `{:error, why}`. A figure that is not read is never a move: the
  result is `:unreadable`. For `down` and `up` both must be read and the change must be in the
  direction and at least the margin, so an unchanged figure is never met; `at most` and `at
  least` need only the figure after.
  """
  @spec judge(t(), reading(), reading()) :: {result(), String.t()}
  def judge(%{direction: {limit, bound}} = aim, before, {:ok, now}) do
    met? = if limit == :at_most, do: now <= bound, else: now >= bound
    word = if limit == :at_most, do: "at most", else: "at least"

    was =
      case before do
        {:ok, b} -> " (before: #{show(b)})"
        _ -> ""
      end

    if met?,
      do: {:moved, "#{describe(aim)}: #{show(now)}, which is #{word} #{show(bound)}#{was}."},
      else:
        {:did_not_move,
         "#{describe(aim)}: #{show(now)}, which is not #{word} #{show(bound)}#{was}. The aim is not met."}
  end

  def judge(aim, {:ok, before}, {:ok, now}) when aim.direction in [:down, :up] do
    wanted = if aim.direction == :down, do: before - now, else: now - before
    word = Atom.to_string(aim.direction)
    margin = if aim.margin > 0, do: " by at least #{show(aim.margin)}", else: ""
    figures = "#{show(before)} before, #{show(now)} after"

    if wanted > 0 and wanted >= aim.margin,
      do: {:moved, "#{describe(aim)}: #{figures}; it moved #{word}#{margin}."},
      else:
        {:did_not_move,
         "#{describe(aim)}: #{figures}; it did not move #{word}#{margin}. The aim is not met."}
  end

  def judge(aim, {:error, was}, {:error, now}),
    do: {:unreadable, "#{describe(aim)}: before the change #{was}; after it #{now}."}

  def judge(aim, {:error, why}, _after),
    do: {:unreadable, "#{describe(aim)}: before the change #{why}."}

  def judge(aim, _before, {:error, why}),
    do: {:unreadable, "#{describe(aim)}: after the change #{why}."}

  @doc "The figure's name, for a comment."
  def describe(%{figure: nil, source: source}), do: "the figure read from #{source_text(source)}"
  def describe(%{figure: name}), do: name

  @doc "Where the figure is read, in words."
  def source_text({:check, name}), do: "the check `#{name}`"
  def source_text({:file, path}), do: "the file `#{path}`"

  defp show(number) do
    if number == Float.round(number, 0),
      do: Integer.to_string(trunc(number)),
      else: :erlang.float_to_binary(number, [:compact, decimals: 4])
  end
end
