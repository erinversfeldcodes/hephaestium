defmodule ControlPlane.Api.Read.Workload do
  @moduledoc """
  A workload as a person looks at it: what it did, how it was made and what ran it, its gates and
  its steps. The workload's own document and its record are not passed on whole.
  """

  alias ControlPlane.{CompletenessVerdict, Text, Workload, WorkloadKind, WorkloadView}

  # Where the skills and the releases the executor is built with are kept.
  @athenaeum "https://github.com/erinversfeldcodes/athenaeum"

  @doc "A workload as a person looks at it."
  @spec workload(%Workload{}) :: map()
  def workload(%Workload{} = w) do
    %{
      id: w.id,
      repository: w.repository,
      ticket_number: w.ticket_number,
      kind: WorkloadKind.of(w.workload),
      lens: WorkloadView.lens(w),
      state: w.state,
      reason: w.reason,
      parent_id: w.parent_id,
      approved_by: WorkloadView.approved_by(w),
      started_at: w.started_at,
      finished_at: w.finished_at,
      settled_at: w.settled_at,
      created_at: w.inserted_at,
      ticket_sha256: WorkloadView.ticket_sha256(w),
      verdict: WorkloadView.completeness_verdict(w),
      provenance: provenance(w),
      agent: agent(w),
      interactive_sessions: ControlPlane.InteractiveSessions.of(w.id),
      tests: tests(w),
      context_use: context_use(w),
      refused: refused(w),
      subagents_started: ControlPlane.Reached.subagents_started(w),
      reached: ControlPlane.Reached.reached(w),
      action_judgements: ControlPlane.ActionJudgements.of_record(w.record),
      trigger: trigger(w),
      pushed: pushed(w),
      branch: branch(w),
      failed_gate: failed_gate(w),
      did: did(w)
    }
  end

  # What a run did, in a sentence, said from what its record holds. It is never what the agent
  # wrote: that is read from its own route, when a person asks for it.
  defp did(%Workload{state: "cancelled"}), do: "Cancelled."

  defp did(%Workload{state: "failed"} = w) do
    case failed_gate(w) do
      nil -> "Failed."
      gate -> "Stopped at the #{gate} gate."
    end
  end

  defp did(%Workload{state: "blocked", record: %{"question" => question}})
       when is_binary(question) and question != "",
       do: "Stopped to ask a question."

  defp did(%Workload{state: "completed"} = w) do
    record = w.record || %{}

    case WorkloadKind.of(w.workload) do
      "review" -> did_review(WorkloadView.lens(w), record["review"] || %{})
      "revision" -> did_revision(record)
      "completeness" -> did_judged(record["completeness"] || %{})
      "gap" -> "Questioned what the ticket is missing."
      _ -> did_implementation(record)
    end
  end

  defp did(_), do: nil

  defp did_implementation(%{"pullRequest" => %{"number" => number} = pull}) do
    case pull["commit"] do
      commit when is_binary(commit) and commit != "" ->
        "Changed the code, pushed #{short(commit)} and opened pull request ##{number}."

      _ ->
        "Opened pull request ##{number}."
    end
  end

  defp did_implementation(_), do: "Finished without opening a pull request."

  defp did_review(lens, review) do
    findings = List.wrap(review["findings"])
    blocking = Enum.count(findings, &(is_map(&1) and &1["blocking"] == true))
    under = "Read the change under the #{lens} lens"

    case findings do
      [] ->
        "#{under} and found nothing."

      _ ->
        "#{under}: #{Text.count(length(findings), "finding")}, #{blocking} #{blocks(blocking)}."
    end
  end

  defp blocks(1), do: "blocks"

  defp blocks(_), do: "block"

  defp did_revision(record) do
    answered = Text.count(length(List.wrap(record["findingAccounts"])), "finding")

    case get_in(record, ["pullRequest", "commit"]) do
      commit when is_binary(commit) and commit != "" ->
        "Answered #{answered} and pushed #{short(commit)}."

      _ ->
        "Answered #{answered}."
    end
  end

  # A verdict kept before the runtime read what could not be checked is read by the same rule.
  defp did_judged(%{"verdict" => verdict} = judged) when is_binary(verdict) do
    judged = CompletenessVerdict.normalise(judged)
    tally = CompletenessVerdict.tally_words(judged)

    case judged["verdict"] do
      "cannot_judge" -> "Could not judge the ticket: #{tally}."
      read -> "Judged the ticket #{String.replace(read, "_", " ")}: #{tally}."
    end
  end

  defp did_judged(_), do: "Judged the ticket."

  defp short(commit), do: String.slice(commit, 0, 7)

  # The first gate that failed or timed out, by name; nil for a run with none.
  defp failed_gate(%Workload{record: %{"gates" => gates}}) when is_list(gates) do
    Enum.find_value(gates, fn
      %{"name" => name, "result" => %{"outcome" => outcome}}
      when is_binary(name) and outcome in ["failed", "timed out", "timed_out"] ->
        name

      _ ->
        nil
    end)
  end

  defp failed_gate(_), do: nil

  # The branch a run pushed, and where the code host shows it; nil for a run that pushed none.
  defp branch(%Workload{repository: repository, record: %{"pushedBranch" => %{"branch" => name}}})
       when is_binary(name) and name != "",
       do: %{name: name, url: "https://github.com/#{repository}/tree/#{name}"}

  defp branch(_), do: nil

  # Why a revision was made: what it was told when it was made. A revision kept before that was
  # recorded is `unknown`, and is not guessed from what it was told to fix. A run that is not a
  # revision has none.
  defp trigger(%Workload{workload: %{"revision" => revision}}) when is_map(revision),
    do: Map.get(revision, "trigger") || %{"kind" => "unknown"}

  defp trigger(_), do: nil

  # The commit a run put on its branch, and where the code host shows it. A run that pushed
  # nothing (a revision of the description only) or whose record was kept before the commit was
  # noted has none.
  defp pushed(%Workload{repository: repository, record: %{"pullRequest" => %{"commit" => sha}}})
       when is_binary(sha) and sha != "",
       do: %{sha: sha, url: "https://github.com/#{repository}/commit/#{sha}"}

  defp pushed(_), do: nil

  # What the run's red-first check found: how many tests it proved, which it flags and whether
  # code with tests to run was left without one.
  defp tests(%Workload{record: record}) do
    proofs = List.wrap((record || %{})["proofs"])

    %{
      proven: Enum.count(proofs, &(&1["verdict"] == "VERDICT_PROVEN")),
      flagged: for(p <- proofs, p["verdict"] != "VERDICT_PROVEN", do: p["path"]),
      untested: (record || %{})["untested"] == true
    }
  end

  # How large the agent's context grew, how often the runtime compacted it and how the cache served
  # it, as the record says. A record that has none is nil, and a figure the message leaves out is
  # nil too (the share) or zero (a count the runtime reported none of), never filled in. The
  # executor writes 64-bit counts as strings, so they are read back as numbers.
  defp context_use(%Workload{record: %{"contextUse" => %{} = used}}) do
    %{
      requests: whole(used["requests"]),
      peak_input_tokens: whole(used["peakInputTokens"]),
      input_tokens: whole(used["inputTokens"]),
      cache_creation_tokens: whole(used["cacheCreationTokens"]),
      cache_read_tokens: whole(used["cacheReadTokens"]),
      cache_read_share: used["cacheReadShare"],
      compactions: whole(used["compactions"])
    }
  end

  defp context_use(_), do: nil

  # What the run asked for and the guardrails refused, as the executor wrote it: the layer, what
  # was asked, and the rule. A record with none, or no record, is an empty list.
  defp refused(%Workload{record: %{"refused" => [_ | _] = refused}}) do
    for %{} = r <- refused, do: %{layer: r["layer"], what: r["what"], why: r["why"]}
  end

  defp refused(_), do: []

  defp whole(count) when is_integer(count), do: count

  defp whole(count) when is_binary(count) do
    case Integer.parse(count) do
      {number, ""} -> number
      _ -> 0
    end
  end

  defp whole(_), do: 0

  # What ran a workload's agent: what it was asked to use, apart from what answered it. What a
  # record does not say is nil, not what was asked for. The session is the one the runtime
  # reported, and the container the one the agent's commands ran in; a record kept before the
  # executor wrote them, or a runtime that reported none, says nil for each.
  defp agent(%Workload{} = w) do
    record = w.record || %{}
    session = if is_map(record["agentSession"]), do: record["agentSession"], else: %{}

    %{
      runtime: ControlPlane.Ledger.runtime(w.workload),
      model_given: Text.blank(WorkloadView.model_asked(w)),
      models_answered: answered(record["modelsAnswered"]),
      configuration_sha256: Text.blank(record["configurationSha256"]),
      session_id: Text.blank(session["sessionId"]),
      container: Text.blank(session["container"])
    }
  end

  defp answered([_ | _] = models), do: models

  defp answered(_), do: nil

  @doc """
  What ran a workload: the control plane that made it and the executor that ran it. A part the
  workload was kept without is `%{known: false}`; it is never filled in from what is set today,
  because a run can only be compared with another by what it ran under.
  """
  @spec provenance(%Workload{}) :: map()
  def provenance(%Workload{} = w) do
    %{control_plane: control_plane(w.provenance), executor: executor(w.repository, w.record)}
  end

  defp control_plane(%{"controlPlaneCommit" => commit} = kept) do
    %{
      known: true,
      commit: commit,
      commit_time: Text.blank(kept["controlPlaneCommitTime"]),
      athenaeum_ref: kept["athenaeumRef"]
    }
  end

  defp control_plane(%{} = kept) when map_size(kept) > 0,
    do: %{known: true, commit: nil, commit_time: nil, athenaeum_ref: kept["athenaeumRef"]}

  defp control_plane(_), do: %{known: false}

  defp executor(_repository, %{"provenance" => %{} = kept} = record) do
    tag = Text.blank(kept["athenaeumTag"])

    %{
      known: true,
      athenaeum_tag: tag,
      athenaeum_commit: Text.blank(kept["athenaeumCommit"]),
      commit: Text.blank(kept["executorCommit"]),
      commit_time: Text.blank(kept["executorCommitTime"]),
      skills: kept["skills"] || [],
      lenses: kept["lenses"] || [],
      release_url: tag && "#{@athenaeum}/releases/tag/#{tag}",
      skill_files:
        skill_files(record["skills"], tag, ControlPlane.SkillJudgements.of_record(record))
    }
  end

  defp executor(_repository, _record), do: %{known: false}

  # The skills the run loaded, each with its hash, how the agent came to have it, and where its
  # text is at the release the run was built with (nil when the release is not known).
  defp skill_files(skills, tag, judged) when is_list(skills) do
    for %{"name" => name} = skill <- skills do
      %{
        name: name,
        sha256: Text.blank(skill["sha256"]),
        use:
          skill["use"]
          |> to_string()
          |> String.replace_prefix("USE_", "")
          |> String.downcase()
          |> Text.blank(),
        url:
          tag &&
            "#{@athenaeum}/blob/#{tag}/#{Text.blank(skill["path"]) || "skills/#{name}/SKILL.md"}",
        # What one short call of the runtime judged of whether the run followed the skill, a
        # reading of a summary to be checked and not a fact; nil where the run was not judged.
        judgement: judged[name]
      }
    end
  end

  defp skill_files(_, _, _), do: []

  @doc """
  The gates a workload ran, each with its name and what it came to: its outcome, why it did not
  run, the check it was left to, how long it took and its exit code, and the last lines it
  printed (at most 40) with how many lines came before them. The output can carry private paths,
  so this is read only behind the login. A record that holds more than 40 lines is cut again here.
  """
  @spec gates(%Workload{}) :: [map()]
  def gates(%Workload{record: %{"gates" => gates}}) when is_list(gates) do
    for %{"name" => name} = gate <- gates do
      result = if is_map(gate["result"]), do: gate["result"], else: %{}

      %{
        name: name,
        outcome: result["outcome"],
        reason: result["reason"],
        ci_check: result["ci_check"],
        duration_ms: result["duration_ms"],
        exit_code: result["exit_code"]
      }
      |> Map.merge(output(gate))
    end
  end

  def gates(%Workload{}), do: []

  @output_lines 40

  # The last lines a gate printed, and how many lines were left out: those the executor left out
  # and any this cuts.
  defp output(gate) do
    text = if is_binary(gate["output"]), do: gate["output"], else: ""

    left_out =
      if is_integer(gate["omittedLines"]) and gate["omittedLines"] > 0,
        do: gate["omittedLines"],
        else: 0

    lines = String.split(text, "\n")
    cut = max(length(lines) - @output_lines, 0)

    %{
      output: lines |> Enum.drop(cut) |> Enum.join("\n"),
      omitted_lines: left_out + cut
    }
  end

  @doc "The steps a workload's record lists, or none."
  @spec steps(%Workload{}) :: [map()]
  def steps(%Workload{record: %{"steps" => steps}}) when is_list(steps), do: steps

  def steps(%Workload{}), do: []
end
