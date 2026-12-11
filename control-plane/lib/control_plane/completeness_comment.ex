defmodule ControlPlane.CompletenessComment do
  @moduledoc """
  The comment a completeness verdict becomes on its ticket.

  A verdict says whether the ticket's goal is met, requirement by requirement, who should
  decide whether to close it, and what is still owed. It is rendered for a person to read.
  Every word in it was written by an agent reading text that other people wrote, so what
  goes into the table and the lists is one line each, with the characters that would break
  a table escaped, and nothing in it can start a heading or a new block.
  """

  @doc """
  The comment for a verdict, as the run record holds it. `closing` says the ticket is being
  closed on it. When it is not, the comment names what holds it open; `epic` and `enabled` (is
  closing on evidence switched on for the repository) are what only the caller knows.
  """
  @spec render(map(), boolean(), keyword()) :: String.t()
  def render(verdict, closing \\ false, opts \\ [])

  # Where the dashboard holds the account, the ticket is told the verdict and how many of each
  # thing there are, and where to read them: the requirements, what is owed and what could not be
  # checked were written by an agent from text other people wrote, and stay behind the login.
  def render(verdict, closing, opts) do
    case Keyword.get(opts, :link) do
      link when is_binary(link) -> summary(verdict, closing, link)
      _ -> in_full(verdict, closing, opts)
    end
  end

  defp summary(verdict, closing, link) do
    requirements = verdict["requirements"] || []
    settled = Enum.count(requirements, &ControlPlane.Evaluations.settled?/1)

    [
      headline(verdict),
      tally(verdict),
      cond do
        closing -> "The evidence supports closing this ticket."
        verdict["decides"] == "evidence" -> "This ticket stays open."
        true -> "A person decides whether to close this ticket."
      end,
      "#{settled} of #{length(requirements)} requirements rest on something observed or tested; " <>
        "#{length(verdict["owed"] || [])} owed; #{length(verdict["could_not_check"] || [])} could not be checked.",
      "Read them, signed in, on the dashboard: #{link}",
      closing(closing)
    ]
    |> Enum.reject(&(&1 in [nil, ""]))
    |> Enum.join("\n\n")
  end

  defp in_full(verdict, closing, opts) do
    [
      headline(verdict),
      deciding(verdict, closing, opts),
      tally(verdict),
      table(verdict["requirements"] || []),
      goal(verdict["goal"]),
      owed(verdict["owed"] || []),
      list("Not filed", verdict["not_filed"] || []),
      list("Could not check", verdict["could_not_check"] || []),
      written(verdict),
      closing(closing)
    ]
    |> Enum.reject(&(&1 in [nil, ""]))
    |> Enum.join("\n\n")
  end

  @doc """
  The comment for a proposal made into tickets: what was made, what each waits for, and what
  could not be. None is approved, so the comment says what starts the work.
  """
  @spec proposed([{String.t(), integer()}], [String.t()], [map()]) :: String.t()
  def proposed(made, problems, tickets, link \\ nil)

  # The tickets are public in their own right; the comment names them by number only.
  def proposed(made, problems, _tickets, link) when is_binary(link) do
    numbers = Enum.map_join(made, ", ", fn {_title, number} -> "##{number}" end)

    intro =
      if made == [],
        do: "**Hephaestium:** could not make any of the tickets it proposed.",
        else:
          "**Hephaestium:** proposed #{length(made)} tickets to close the gap (#{numbers}), each a sub-issue of this ticket. None is approved: add `heph:ready` to each one you want worked."

    [
      intro,
      if(problems != [], do: "#{length(problems)} could not be done."),
      "Read them, signed in, on the dashboard: #{link}"
    ]
    |> Enum.reject(&(&1 in [nil, ""]))
    |> Enum.join("\n\n")
  end

  def proposed(made, problems, tickets, nil) do
    waits = Map.new(tickets, &{&1["title"], &1["dependsOn"] || []})

    lines =
      for {title, number} <- made do
        wait =
          case waits[title] do
            [] -> ""
            names -> " (waits for #{Enum.map_join(names, ", ", &line/1)})"
          end

        "- ##{number} #{line(title)}#{wait}"
      end

    intro =
      if made == [],
        do: "**Hephaestium:** could not make any of the tickets it proposed.",
        else:
          "**Hephaestium:** proposed these tickets to close the gap, each a sub-issue of this ticket. None is approved: add `heph:ready` to each one you want worked."

    [intro, Enum.join(lines, "\n"), list("Could not be done", problems)]
    |> Enum.reject(&(&1 in [nil, ""]))
    |> Enum.join("\n\n")
  end

  @refusal "the verdict does not pass the completeness contract: "

  @doc """
  The comment for an evaluation that ended without a verdict. `second_attempt` says whether
  it was already the second try after a refusal. The reason is what the executor reported:
  for a refused verdict, the contract's own words, with a path into the verdict that a
  person would have to count their way through, so the path is put in words.
  """
  @spec failure(String.t(), boolean()) :: String.t()
  def failure(reason, second_attempt) do
    what =
      if String.starts_with?(reason, @refusal),
        do: refused(String.replace_prefix(reason, @refusal, ""), second_attempt),
        else: sentence(reason)

    "**Hephaestium:** a completeness evaluation could not be completed: #{what} No judgement was recorded, so the ticket's state is as it was. It is judged again on the next scheduled check."
  end

  defp refused(fault, second_attempt) do
    tried =
      if second_attempt,
        do: " This was already the second attempt, told what was wrong the first time.",
        else: ""

    "the agent's verdict broke the rules of the completeness contract, at #{place(fault)}.#{tried}"
  end

  # `/requirements/1/evidence/kind: "x" is not one of ...` becomes
  # `requirement 2, evidence kind: "x" is not one of ...`. A path counts from zero; a person
  # counts from one.
  defp place(fault) do
    fault = line(fault)

    case Regex.run(~r{^(/[A-Za-z0-9_]+(?:/[A-Za-z0-9_]+)*): (.*)$}, fault) do
      [_, path, message] -> "#{path |> String.split("/", trim: true) |> in_words()}: #{message}"
      _ -> fault
    end
  end

  defp in_words(segments) do
    segments
    |> Enum.chunk_every(2, 1, [nil])
    |> Enum.map(fn [segment, next] ->
      cond do
        match?({_, ""}, Integer.parse(segment)) ->
          {number, ""} = Integer.parse(segment)
          Integer.to_string(number + 1)

        next && match?({_, ""}, Integer.parse(next)) ->
          String.replace_suffix(segment, "s", "")

        true ->
          words(segment)
      end
    end)
    |> Enum.join(" ")
    |> String.replace(~r/^(\S+ \d+) /, "\\1, ")
  end

  @doc """
  What keeps a ticket open that a verdict on its evidence would otherwise close, each as a line
  of words. `epic` and `enabled` are what the verdict does not say: that the tracker holds
  sub-issues under the ticket, and whether closing on evidence is on for the repository.
  """
  @spec holding(map(), keyword()) :: [String.t()]
  def holding(verdict, opts \\ []) do
    requirements = verdict["requirements"]

    unsettled =
      for {requirement, number} <- Enum.with_index(requirements || [], 1),
          not ControlPlane.Evaluations.settled?(requirement) do
        "requirement #{number} (#{line(requirement["text"])}) rests on #{rests_on(requirement)}, not on something observed or tested"
      end

    [
      if(verdict["verdict"] != "met",
        do: "the verdict is #{verdict_words(verdict["verdict"])}"
      ),
      if(Keyword.get(opts, :epic, verdict["epic"] == true),
        do: "it is an epic, which a person judges complete"
      )
    ]
    |> Enum.reject(&is_nil/1)
    |> Kernel.++(for item <- verdict["owed"] || [], do: "owed: #{line(item["what"])}")
    |> Kernel.++(for note <- verdict["could_not_check"] || [], do: "not checked: #{line(note)}")
    |> Kernel.++(
      if is_list(requirements) and requirements != [], do: [], else: ["it lists no requirements"]
    )
    |> Kernel.++(unsettled)
    |> Kernel.++(
      if Keyword.get(opts, :uncalibrated, false),
        do: [
          "the judge of completeness is below its calibration threshold, so a person decides whether to close it"
        ],
        else: []
    )
    |> Kernel.++(
      if Keyword.get(opts, :enabled, true),
        do: [],
        else: ["closing on evidence is not switched on for this repository"]
    )
  end

  defp rests_on(%{"settled_by" => by, "evidence" => %{"kind" => kind}}),
    do: "#{words(kind)} evidence (settled by #{words(by)})"

  defp rests_on(%{"settled_by" => by}), do: "no evidence (settled by #{words(by)})"
  defp rests_on(_), do: "no evidence"

  defp closing(true),
    do:
      "Hephaestium is closing this ticket on this evidence. Reopen it if the verdict is wrong; a reopened ticket is taken as the verdict having been wrong."

  defp closing(false), do: ""

  defp headline(%{"verdict" => "cannot_judge"} = verdict) do
    "**Hephaestium:** tried to judge whether this ticket's goal is met, at `#{short(verdict["commit"])}` of the default branch: **it could not be judged**."
  end

  defp headline(verdict) do
    "**Hephaestium:** judged whether this ticket's goal is met, at `#{short(verdict["commit"])}` of the default branch: **#{words(verdict["verdict"])}**."
  end

  # How many requirements were met, and how many were not checked, where any was not: a
  # requirement that could not be checked is not counted as unmet.
  defp tally(verdict) do
    if ControlPlane.CompletenessVerdict.tally(verdict).not_checked > 0,
      do: "Requirements: #{ControlPlane.CompletenessVerdict.tally_words(verdict)}.",
      else: ""
  end

  # What the model wrote, where the runtime reads the verdict differently.
  defp written(%{"written_verdict" => written, "verdict" => read}) when written != read,
    do:
      "The judge wrote `#{words(written)}`; it is read as `#{words(read)}` because what it could not check is not counted as unmet."

  defp written(_), do: ""

  defp verdict_words("cannot_judge"), do: "that it could not be judged"
  defp verdict_words(other), do: words(other)

  defp status_words("cannot_judge"), do: "not checked"
  defp status_words(status), do: words(status)

  defp deciding(%{"decides" => "evidence"}, true, _opts),
    do: "The evidence supports closing this ticket."

  # The evidence could settle it, and something else keeps it open: each thing is named.
  defp deciding(%{"decides" => "evidence"} = verdict, false, opts) do
    case holding(verdict, opts) do
      [] ->
        "This ticket stays open."

      reasons ->
        Enum.join(["This ticket stays open, because:" | Enum.map(reasons, &"- #{&1}")], "\n")
    end
  end

  defp deciding(verdict, _closing, _opts) do
    stays =
      if verdict["verdict"] == "owed",
        do: " The ticket stays open until what is owed is settled.",
        else: ""

    "A person decides whether to close this ticket: #{sentence(verdict["decides_because"])}#{stays}"
  end

  defp table([]), do: ""

  defp table(requirements) do
    rows =
      requirements
      |> Enum.with_index(1)
      |> Enum.map(fn {requirement, number} ->
        evidence = requirement["evidence"] || %{}

        "| #{number} | #{cell(requirement["text"])} | #{cell(requirement["settled_by"])} | #{cell(status_words(requirement["status"]))} | #{evidence_cell(evidence)} | #{cell(requirement["gap"])} |"
      end)

    Enum.join(
      [
        "| # | Requirement | Settled by | Status | Evidence | Gap or next step |",
        "|---|---|---|---|---|---|" | rows
      ],
      "\n"
    )
  end

  defp evidence_cell(%{"kind" => kind, "where" => where}), do: cell("#{kind}: #{where}")
  defp evidence_cell(_), do: ""

  defp goal(%{"status" => status, "why" => why}),
    do: "Goal: #{words(status)}. #{line(why)}"

  defp goal(_), do: ""

  defp owed([]), do: ""

  defp owed(items) do
    lines =
      for item <- items do
        "- #{line(item["what"])} (run: `#{code(item["run"])}`; when: #{line(item["when"])}; settled by: #{line(item["settled_by"])})#{needs_action(item)}"
      end

    Enum.join(["Owed:" | lines], "\n")
  end

  # An item that never comes about by itself says what is to be done and who does it. One
  # without the fields is shown as before.
  defp needs_action(%{"arrival" => "needs_action", "action" => %{"do" => what, "who" => who}}),
    do: " Needs action: #{line(what)} (#{line(who)})"

  defp needs_action(_), do: ""

  defp list(_title, []), do: ""

  defp list(title, items),
    do: Enum.join(["#{title}:" | Enum.map(items, &"- #{line(&1)}")], "\n")

  defp short(commit) when is_binary(commit), do: String.slice(commit, 0, 7)
  defp short(_), do: "an unknown commit"

  defp words(nil), do: ""
  defp words(text), do: text |> to_string() |> String.replace("_", " ")

  # One line that ends in exactly one full stop, whether or not the agent wrote one.
  defp sentence(text), do: text |> line() |> String.trim_trailing(".") |> Kernel.<>(".")

  # One line, with nothing that starts a block.
  defp line(nil), do: ""

  defp line(text) do
    text
    |> to_string()
    |> String.replace(~r/\s+/, " ")
    |> String.trim()
  end

  # One line that is also safe inside a table cell.
  defp cell(text), do: text |> line() |> String.replace("|", "\\|")

  # A command inside backticks must not be able to end them.
  defp code(text), do: text |> line() |> String.replace("`", "'")
end
