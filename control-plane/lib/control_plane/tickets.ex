defmodule ControlPlane.Tickets do
  @moduledoc """
  What a ticket shows of its workload: its labels move as the workload progresses,
  and a comment says how it ended.

  The label `heph:ready` is the approval, so a workload that has started spends it.
  A workload that completed has opened a pull request, and the ticket is not done
  until that pull request's required checks are green, so its label does not
  change here. Writing to GitHub can fail, and that never changes how a workload
  ended: it is logged, and what could not be written is returned.
  """

  import ControlPlane.WorkloadState, only: [is_failed: 1]
  require Logger

  alias ControlPlane.{
    Account,
    Amounts,
    CompletenessComment,
    Dashboard,
    Diagnoses,
    Evaluations,
    Events,
    Gaps,
    PullRequestComments,
    ReadyRemovals,
    Reviews,
    RevisionNeeded,
    Spend,
    Tracker,
    Workload,
    WorkloadView,
    Workloads,
    Text
  }

  @ready "heph:ready"
  @running "heph:running"
  @failed "heph:failed"
  @blocked "heph:blocked"
  @done "heph:done"

  # The labels that say where a ticket is. `heph:ready` is a person's approval, not one of
  # them, so setting a state never takes it away.
  @states [@running, @done, @failed, @blocked]

  @doc "The labels that say where a ticket is."
  @spec states() :: [String.t()]
  def states, do: @states

  @doc """
  Leave a ticket with one state label, or none when `state` is nil: the others it has are
  removed and `state` added if it is not there. `heph:ready` is a person's and stays.
  """
  @spec keep_state(String.t(), integer(), [String.t()], String.t() | nil) ::
          :ok | {:error, String.t()}
  def keep_state(repository, number, labels, state) do
    removals =
      for label <- @states, label != state, label in labels do
        ok(Tracker.remove_label(repository, number, label))
      end

    addition =
      if state && state not in labels,
        do: [ok(Tracker.add_label(repository, number, state))],
        else: []

    first_error(removals ++ addition)
  end

  # The units a cost is in, in the order a person reads them: dollars, tokens, credits.
  @units ["COST_UNIT_USD", "COST_UNIT_TOKENS", "COST_UNIT_CREDITS"]

  @doc """
  The workload has started: add the running label and then remove the ready one,
  in that order, so the ticket is never without a state.
  """
  @spec started(%Workload{}) :: :ok | {:error, String.t()}
  def started(%Workload{workload: %{"revision" => _}}), do: :ok
  def started(%Workload{workload: %{"review" => _}}), do: :ok
  def started(%Workload{workload: %{"completeness" => _}}), do: :ok
  def started(%Workload{workload: %{"gap" => _}}), do: :ok

  def started(workload) do
    first_error(
      state_labels(workload, @running) ++
        [remove_label(workload, @ready)]
    )
  end

  @doc """
  The workload has ended: leave the label that says how, and a comment, and have its pull
  request settled at once when webhooks are on, because no webhook says that it ended.
  """
  @spec ended(%Workload{}) :: :ok | {:error, String.t()}
  # A judgement made again on purpose belongs to no ticket and no pull request: nothing is said
  # of it on either.
  def ended(%Workload{provenance: %{"calibrationRepeatOf" => _}}), do: :ok

  # The limit refused the run, which says nothing of the work: it is queued again, the labels
  # stay, and a ticket whose own run it was is told once.
  def ended(%Workload{state: "limited"} = workload) do
    resets_at = Events.resets_at(workload.id)

    case Workloads.queue_again(workload, resets_at) do
      {:ok, _copy} -> paused(workload, resets_at)
      :already -> :ok
    end
  end

  def ended(%Workload{} = workload) do
    result = finish(workload)
    # What the agent proposed is filed whatever became of the ticket's own labels and comment, and
    # a proposal that could not be filed never changes how the ending went.
    :ok = ControlPlane.FollowUps.file(workload)
    ControlPlane.Webhooks.wake_settling(workload)
    result
  end

  defp paused(%Workload{workload: %{"review" => _}}, _resets_at), do: :ok
  defp paused(%Workload{workload: %{"completeness" => _}}, _resets_at), do: :ok
  defp paused(%Workload{workload: %{"gap" => _}}, _resets_at), do: :ok

  defp paused(workload, resets_at) do
    wait =
      if resets_at,
        do: "once the limit resets (#{DateTime.to_iso8601(resets_at)})",
        else: "when the limit allows it; the runtime did not say when that is"

    comment_on(
      workload,
      "**Hephaestium:** Claude's usage limit stopped this run. Nothing about the work failed: it is queued again, and will be taken up #{wait}."
    )
  end

  # A review reads a pull request and says nothing on the ticket by itself: what its
  # verdict means for the ticket is decided where the verdicts are counted. What it found
  # is written on the pull request, where a person reviewing it looks.
  defp finish(%Workload{workload: %{"review" => _}} = workload),
    do: PullRequestComments.review(workload)

  # A completeness evaluation judges a ticket and changes no label: what it found is a
  # comment on the ticket, and a person or a later decision acts on it.
  defp finish(%Workload{workload: %{"completeness" => _}} = workload), do: evaluated(workload)

  # A step of the questioning says what it found as a comment, and changes no label: a
  # person's reply, and a person's approval of any ticket it proposed, are what act.
  defp finish(%Workload{workload: %{"gap" => _}} = workload), do: stepped(workload)

  # A revision that failed may only have found its pull request merged and its branch gone.
  # Then the work did not fail: the workload is not needed, and the ticket keeps the label the
  # merge gave it and gets no comment.
  defp finish(%Workload{state: state, workload: %{"revision" => _}} = workload)
       when is_failed(state) do
    case RevisionNeeded.check(workload) do
      {:not_needed, reason} -> Workloads.not_needed(workload.id, reason)
      :needed -> revised(workload)
    end
  end

  defp finish(%Workload{} = workload), do: revised(workload)

  # A revision's account is on the pull request as well as the ticket.
  defp revised(%Workload{} = workload),
    do: first_error([end_ticket(workload), PullRequestComments.revision(workload)])

  defp evaluated(%Workload{state: "completed", record: %{"completeness" => verdict}} = workload)
       when is_map(verdict) do
    closing =
      Evaluations.closing?(workload.repository) and not Evaluations.epic?(workload) and
        Evaluations.may_close?(workload, verdict)

    # The reason is on the ticket before it is closed, so a closure is never without one.
    held = [
      epic: Evaluations.epic?(workload),
      enabled: Evaluations.closing?(workload.repository),
      uncalibrated: Evaluations.uncalibrated?(workload),
      link: Dashboard.ticket_link(workload.repository, workload.ticket_number)
    ]

    with :ok <- post(workload, CompletenessComment.render(verdict, closing, held)),
         :ok <- if(closing, do: close(workload), else: :ok) do
      # What the verdict found missing is asked about, when the goal is not met.
      Gaps.after_verdict(workload, verdict)
      :ok
    end
  end

  defp evaluated(%Workload{state: "completed"} = workload),
    do:
      post(
        workload,
        "**Hephaestium:** a completeness evaluation ended but left no verdict in its record."
      )

  # A verdict that was refused is tried once more before anyone is told: the first failure is
  # the agent's to correct, and a comment for each would be noise. If it cannot be tried, or
  # the retry is refused too, the ticket is told.
  defp evaluated(%Workload{} = workload) do
    with true <- Evaluations.retryable?(workload),
         {:started, _id} <- Evaluations.retry(workload) do
      :ok
    else
      _ -> announce_failed(workload)
    end
  end

  defp close(workload), do: ok(Tracker.close_ticket(workload.repository, workload.ticket_number))

  # A step's own words are the comment, as written, up to what a comment can hold.
  @comment_limit 60_000

  defp stepped(
         %Workload{state: "completed", record: %{"gap" => %{"step" => "proposal"} = kept}} =
           workload
       ) do
    {made, problems} = Gaps.create(kept["tickets"] || [], workload.repository)
    link = Dashboard.ticket_link(workload.repository, workload.ticket_number)
    post(workload, CompletenessComment.proposed(made, problems, kept["tickets"] || [], link))
  end

  defp stepped(%Workload{state: "completed", record: %{"gap" => %{"text" => text}}} = workload)
       when is_binary(text) do
    case Dashboard.ticket_link(workload.repository, workload.ticket_number) do
      nil ->
        post(
          workload,
          "**Hephaestium:** a step in working out what is missing.\n\n" <>
            String.slice(text, 0, @comment_limit)
        )

      link ->
        post(
          workload,
          "**Hephaestium:** took a step in working out what is missing. Read it, signed in, on the dashboard: #{link}"
        )
    end
  end

  defp stepped(%Workload{state: "completed"} = workload),
    do:
      post(
        workload,
        "**Hephaestium:** a step in working out what is missing ended but left nothing in its record."
      )

  # A step the executor refused is tried once more before anyone is told, as a refused
  # verdict is: the first failure is the agent's to correct. If it cannot be tried, or the
  # retry is refused too, the ticket is told.
  defp stepped(%Workload{} = workload) do
    with true <- Gaps.retryable?(workload),
         {:started, _id} <- Gaps.retry(workload) do
      :ok
    else
      _ -> announce_step_failed(workload)
    end
  end

  defp announce_step_failed(%Workload{} = workload) do
    why = Dashboard.said_reason(workload)

    post(
      workload,
      "**Hephaestium:** a step in working out what is missing could not be completed: #{why}. A person's next reply starts another."
    )
  end

  defp announce_failed(%Workload{} = workload) do
    why = Dashboard.said_reason(workload)
    second_attempt = WorkloadView.completeness_refused(workload) not in [nil, ""]

    post(workload, CompletenessComment.failure(why, second_attempt))
  end

  defp post(workload, text),
    do: comment_on(workload, text)

  defp end_ticket(%Workload{state: state} = workload) when is_failed(state) do
    # Proposing a ticket for a repeated cause never stops this one being told.
    :ok = Diagnoses.raise_repeated(workload)

    first_error(
      state_labels(workload, @failed) ++
        [
          comment(workload)
        ]
    )
  end

  defp end_ticket(%Workload{state: "blocked"} = workload) do
    first_error(
      state_labels(workload, @blocked) ++
        [
          comment(workload)
        ]
    )
  end

  # Work is cancelled because its ticket closed, and a closed ticket is told nothing.
  defp end_ticket(%Workload{state: "cancelled"} = workload) do
    removed = remove_label(workload, @running)
    first_error([removed, if(closed?(workload), do: :ok, else: comment(workload))])
  end

  defp end_ticket(%Workload{state: "completed"} = workload), do: first_error([comment(workload)])

  defp end_ticket(_workload), do: :ok

  @doc """
  The workload's pull request has been looked at and the ticket settled: `:done` when
  its required checks are green (or it was merged), `{:failed, names}` when some
  are not, `:abandoned` when it was closed without merging.
  """
  @spec settled(%Workload{}, :done | {:failed, [String.t()]} | :abandoned) ::
          :ok | {:error, String.t()}
  def settled(workload, verdict, notes \\ nil)

  def settled(workload, :done, notes), do: settled(workload, {:done, nil}, notes)

  def settled(workload, {:done, merge}, notes) do
    first_error(
      state_labels(workload, @done) ++
        [
          note(
            workload,
            ready_text(workload, notes) <>
              merged(merge) <> if(notes, do: "\n\n" <> notes, else: "")
          )
        ]
    )
  end

  # The ticket's own pull request changes nothing against the base because another change
  # landed what it would have. The ticket is done by that change, not failed, and the goal judge
  # reads the base as it does for a merged ticket.
  def settled(workload, {:landed_elsewhere, landing}, _notes) do
    first_error(
      state_labels(workload, @done) ++
        [
          note(
            workload,
            "the ticket's own pull request was closed unmerged: it changes nothing against the " <>
              "base now, because #{landing_names(landing)} landed what it would have. This is " <>
              "not a failure." <> goal_sentence(Evaluations.enabled?(workload.repository))
          )
        ]
    )
  end

  # The checks were green and the reviews did not approve it.
  def settled(workload, {:review_failed, lenses, extra}, _notes) do
    first_error(
      state_labels(workload, @failed) ++
        [
          note(
            workload,
            "the pull request's checks are green and its review did not approve it: #{Enum.join(lenses, ", ")}.\n\n#{extra}"
          )
        ]
    )
  end

  def settled(workload, {:failed, names}, notes),
    do: settled(workload, {:failed, names, nil}, notes)

  def settled(workload, {:failed, names, extra}, _notes) do
    first_error(
      state_labels(workload, @failed) ++
        [
          note(
            workload,
            "the pull request's required checks did not pass: #{Enum.join(names, ", ")}." <>
              reran(workload) <> if(extra, do: "\n\n" <> extra, else: "")
          )
        ]
    )
  end

  # Some of the checks that failed are ones the ruleset does not require: the ticket says which
  # are and which are not, and does not call a check that is not required one that must pass.
  def settled(workload, {:failed, _names, extra, {:checks, required, other}}, _notes) do
    first_error(
      state_labels(workload, @failed) ++
        [
          note(
            workload,
            failed_checks(required, other) <>
              reran(workload) <> if(extra, do: "\n\n" <> extra, else: "")
          )
        ]
    )
  end

  # Handed to a person to decide: the cause is not one a revision could mend, and the text says
  # why and what they decide.
  def settled(workload, {:blocked, names, text}, _notes) do
    first_error(
      state_labels(workload, @blocked) ++
        [
          note(
            workload,
            "the pull request is blocked on a decision, and was not revised, for: #{Enum.join(names, ", ")}.#{reran(workload)}\n\n#{text}\n\n#{how_to_answer()}"
          )
        ]
    )
  end

  def settled(workload, {:conflicted, extra}, _notes) do
    first_error(
      state_labels(workload, @failed) ++
        [
          note(
            workload,
            "the pull request conflicts with its base branch, so GitHub runs no checks on it. #{extra}"
          )
        ]
    )
  end

  # A pull request closed without merging: whoever closed it knows, so only the label goes.
  def settled(workload, :abandoned, _notes), do: first_error([remove_label(workload, @running)])

  @doc "The commits, and the pull requests where a subject names one, that landed a ticket's goal, in words."
  @spec landing_names([map()]) :: String.t()
  def landing_names(landing) do
    landing
    |> Enum.map(fn
      %{"pullRequest" => number, "sha" => sha} when is_integer(number) ->
        "##{number} (#{String.slice(sha, 0, 7)})"

      %{"sha" => sha} ->
        "commit #{String.slice(sha, 0, 7)}"
    end)
    |> Enum.join(", ")
    |> then(&"one of the base's changes since the run began (#{&1})")
  end

  # Where a person answers a hand-over, and what each answer does: the only steps the comment
  # may describe are ones the dashboard has.
  defp how_to_answer,
    do:
      "Answer it on this ticket's page of the dashboard: confirm the explanation (the pull request stays here for you to act on), " <>
        "or say it is wrong with a reason, and the failing checks are revised with your reason in the run's instructions. " <>
        "Approving the ticket again also resumes it."

  @doc """
  A person answered what the pull request was handed over for. A confirmation is said on the
  ticket and changes nothing else. Saying it is wrong puts the ticket back in flight: the running
  label is set, the blocked one goes, and the comment says whose answer it is and why.
  """
  @spec hand_over_answered(%Workload{}, String.t(), String.t(), String.t() | nil) ::
          :ok | {:error, String.t()}
  def hand_over_answered(workload, "wrong", login, reason) do
    first_error(
      state_labels(workload, @running) ++
        [
          comment_on(
            workload,
            "**Hephaestium:** #{login} says the explanation for handing the pull request over is wrong: #{reason}\n\nThe failing checks will be revised, with that reason in the run's instructions."
          )
        ]
    )
  end

  def hand_over_answered(workload, "confirm", login, reason) do
    said = if reason in [nil, ""], do: "", else: ": #{reason}"

    comment_on(
      workload,
      "**Hephaestium:** #{login} confirmed the explanation for handing the pull request over#{said}\n\nThe pull request stays for a person to act on."
    )
  end

  defp failed_checks([], other),
    do:
      "the pull request's checks did not pass, and the ones that failed are not required by its ruleset: #{Enum.join(other, ", ")}."

  defp failed_checks(required, other),
    do:
      "the pull request's required checks did not pass: #{Enum.join(required, ", ")}. These failed too and are not required: #{Enum.join(other, ", ")}."

  @resume_removes ["heph:ready", "heph:failed", "heph:done", "heph:blocked"]

  @doc """
  A maintainer re-approved a ticket whose pull request is open, and it is being worked on
  again (#131): the running label is added, whichever state labels the ticket has are
  removed (and no label it does not have is asked to go), and a comment says who resumed
  which pull request.
  """
  @spec resumed(%Workload{}, [String.t()], String.t(), String.t() | nil) ::
          :ok | {:error, String.t()}
  def resumed(%Workload{} = workload, labels, login, url) do
    back_in_flight(
      workload,
      labels,
      "**Hephaestium:** resumed by #{login}. The pull request #{url || WorkloadView.pull_request_url(workload)} will be looked at again, and revised if its checks or its reviews call for it."
    )
  end

  @doc "The ticket is started again: it waits for its new run, and the request is spent."
  @spec restarted(%Workload{}, [String.t()]) :: :ok | {:error, String.t()}
  def restarted(%Workload{} = workload, labels) do
    removes = ["heph:restart" | @resume_removes]
    first_error(for label <- removes, label in labels, do: remove_label(workload, label))
  end

  # A re-approved ticket is being worked on again: it says so by its labels, and in a comment.
  defp back_in_flight(workload, labels, said) do
    first_error(
      [add_label(workload, @running)] ++
        for(label <- @resume_removes, label in labels, do: remove_label(workload, label)) ++
        [comment_on(workload, said)]
    )
  end

  @doc """
  A re-approval asked for the pull request of a pushed branch to be opened and it could not
  be: the failed label goes, the running one is set, and the ticket says why.
  """
  @spec not_opened(%Workload{}, [String.t()], String.t()) :: :ok | {:error, String.t()}
  def not_opened(%Workload{} = workload, labels, why) do
    back_in_flight(
      workload,
      labels,
      "**Hephaestium:** the branch is pushed and its pull request could not be opened: #{why}. No agent runs; each settle pass tries again."
    )
  end

  @doc """
  The pull request's checks really failed and a revision has been started: the ticket
  says which, and that the agent will investigate on the same branch. The labels do
  not change: the ticket is still being worked on.
  """
  @spec revising(%Workload{}, [String.t()], pos_integer(), pos_integer()) ::
          :ok | {:error, String.t()}
  def revising(workload, names, attempt, max) do
    note(
      workload,
      "the pull request's checks did not pass: #{Enum.join(names, ", ")}. Starting revision #{attempt} of #{max}: the agent will investigate and push a fix to the same branch."
    )
  end

  @doc """
  The pull request's reviews found something that blocks and a revision has been
  started: the ticket says which lenses, and that the agent will address the
  blocking findings on the same branch. The labels do not change.
  """
  @spec revising_for_review(%Workload{}, [String.t()], pos_integer(), pos_integer()) ::
          :ok | {:error, String.t()}
  def revising_for_review(workload, names, attempt, max) do
    note(
      workload,
      "the pull request's review found problems that block it: #{Enum.join(names, ", ")}. Starting revision #{attempt} of #{max}: the agent will address the blocking findings on the same branch."
    )
  end

  @doc """
  The pull request's branch was behind its base and the base merged into it cleanly: the host
  brought it in and no revision was used. The ticket names the commits that came in and says
  the checks and reviews run again on the new head.
  """
  @spec base_brought_in(%Workload{}, [String.t()]) :: :ok | {:error, String.t()}
  def base_brought_in(workload, commits) do
    list = Enum.map_join(commits, "\n", &"- #{&1}")

    note(
      workload,
      "the base branch had moved and merged into the pull request's branch without a conflict, so it was brought in without a revision. The checks and reviews run again on the new head, and no earlier approval carries over. Came in:\n#{list}"
    )
  end

  @doc """
  Say on the ticket that the log of a failed check could not be read, and why, and that the
  next pass will look again: no revision is started on a failure nobody read.
  """
  @spec log_unread(%Workload{}, [{String.t(), String.t()}], pos_integer(), pos_integer()) ::
          :ok | {:error, String.t()}
  def log_unread(workload, lines, pass, max) do
    list = Enum.map_join(lines, "\n", fn {name, why} -> "- #{name}: #{why}" end)

    note(
      workload,
      "a check failed and what it printed could not be read (pass #{pass} of #{max}). No revision is started until it can be; it will be read again.\n#{list}"
    )
  end

  @doc """
  The pull request conflicts with its base, so GitHub runs no checks on it: a revision has
  been started, and the ticket names the files both sides changed where the host gives them.
  """
  def revising_for_conflict(workload, files, attempt, max) do
    where =
      if files == [], do: "", else: " Both sides changed: #{Enum.join(files, ", ")}."

    note(
      workload,
      "the pull request conflicts with its base branch, so GitHub runs no checks on it.#{where} Starting revision #{attempt} of #{max}: the agent will bring the base in, resolve the conflicts and push to the same branch."
    )
  end

  # What a green, approved pull request claims: that its checks are green and, if reviews
  # were asked for, that they approved it. Neither says the ticket's goal is met. Where the
  # ticket is judged after the merge, the comment says it will be; elsewhere it says the goal
  # is for a person to judge, and says when no review was asked for.
  defp reviews_asked?(workload) do
    case Workloads.pull_request_number(workload) do
      {:ok, number} -> Reviews.asked?(workload, number)
      _ -> false
    end
  end

  defp ready_text(workload, notes) do
    # A review approved it only if the notes carry a verdict line for a lens. The header
    # alone is also written when nothing ran, with only what no lens looked at.
    reviewed? = is_binary(notes) and Regex.match?(~r/^- [a-z0-9][a-z0-9-]*: /m, notes)

    said =
      cond do
        reviewed? ->
          "the pull request's checks are green and its reviews approved it."

        # A pass that finds the pull request already merged reads no verdicts, which is not
        # the same as none having been asked for.
        reviews_asked?(workload) ->
          "the pull request's checks are green. Reviews were asked for; what they said is on the pull request."

        true ->
          "the pull request's checks are green. No review was asked for."
      end

    said <> goal_sentence(Evaluations.enabled?(workload.repository))
  end

  defp goal_sentence(true),
    do:
      " Hephaestium judges whether the ticket's goal is met once it merges, against what is on the default branch, and comments with its verdict."

  defp goal_sentence(false),
    do:
      " Hephaestium has not judged whether the ticket's goal is met: that is for a person, against the ticket."

  defp merged(nil), do: ""
  defp merged(:merged), do: " Hephaestium merged it."
  defp merged({:not_merged, reason}), do: " Not merged: #{reason}."

  # Which cancelled checks were re-run first, if any, and how often.
  defp reran(%{reruns: reruns}) when is_map(reruns) and map_size(reruns) > 0 do
    times = reruns |> Map.values() |> Enum.max()
    " Cancelled checks were re-run #{times} times first."
  end

  defp reran(_), do: ""

  @doc """
  The latest edit made to the ticket since the text the workload carries was read, that the
  ticket has not been told about: its time, or nil. A revision started without a new approval
  keeps the approved text (ADR 0020), so an edit after it is not used until a person
  approves again. A ticket whose edits cannot be read is not told, and is asked again at the
  next revision.
  """
  @spec unused_edit(%Workload{}) :: DateTime.t() | nil
  def unused_edit(%Workload{} = workload) do
    read = Workloads.ticket_read_at(workload)
    told = Workloads.edit_told_at(workload)

    case Tracker.ticket_edits(workload.repository, workload.ticket_number) do
      {:ok, edits} ->
        edits
        |> Enum.map(& &1.at)
        |> Enum.filter(&match?(%DateTime{}, &1))
        |> Enum.filter(&(DateTime.compare(&1, read) == :gt))
        |> Enum.filter(&(told == nil or DateTime.compare(&1, told) == :gt))
        |> Enum.max(DateTime, fn -> nil end)

      {:error, message} ->
        Logger.warning(
          "could not read the edits of #{workload.repository}##{workload.ticket_number}: #{message}"
        )

        nil
    end
  end

  @doc "Tell the ticket that it was edited, and that the revision started does not use the edit."
  @spec edit_not_used(%Workload{}, DateTime.t()) :: :ok | {:error, String.t()}
  def edit_not_used(%Workload{} = workload, edited_at) do
    comment_on(
      workload,
      "**Hephaestium:** the ticket was edited at #{DateTime.to_iso8601(edited_at)}, after the text the agent was given was read. The revision keeps the text that was approved. To have the edit used, label the ticket `heph:ready` again."
    )
  end

  # What a settle pass has to say. A closed ticket is told nothing: there is nobody left to act
  # on it, and its labels are still set by whoever calls this. A ticket the tracker cannot be
  # read for is told, since saying nothing about an open one is the worse mistake.
  defp note(workload, text) do
    url = WorkloadView.pull_request_url(workload)

    if closed?(workload),
      do: :ok,
      else: comment_on(workload, "**Hephaestium:** #{text}\n\nPull request: #{url}")
  end

  @doc "Whether the workload's ticket is closed, as far as the tracker can say."
  @spec closed?(%Workload{}) :: boolean()
  def closed?(workload) do
    match?(
      {:ok, %{state: :closed}},
      Tracker.ticket(workload.repository, workload.ticket_number)
    )
  end

  # Add the state, and remove the other states the ticket has. When its labels cannot be
  # read, only the running label, which a workload ending always has, is asked to go, and the
  # failure is logged so a stale label is not silent.
  defp state_labels(workload, state) do
    labels =
      case Tracker.ticket(workload.repository, workload.ticket_number) do
        {:ok, %{labels: labels}} ->
          labels

        other ->
          Logger.warning(
            "could not read the labels of ticket #{workload.ticket_number}: #{inspect(other)}"
          )

          [@running]
      end

    [add_label(workload, state) | removals(workload, state, labels)]
  end

  defp removals(workload, state, labels),
    do: for(label <- @states, label != state, label in labels, do: remove_label(workload, label))

  defp add_label(workload, label),
    do: ok(Tracker.add_label(workload.repository, workload.ticket_number, label))

  # Noted before the call, since its delivery may be heard before the call returns.
  defp remove_label(workload, @ready) do
    %{repository: repository, ticket_number: number} = workload
    :ok = ReadyRemovals.expect(repository, number)

    with {:error, _} = error <- ok(Tracker.remove_label(repository, number, @ready)) do
      # It was not taken off, so the next removal heard is a person's.
      :ok = ReadyRemovals.forget(repository, number)
      error
    end
  end

  defp remove_label(workload, label),
    do: ok(Tracker.remove_label(workload.repository, workload.ticket_number, label))

  defp comment(workload), do: comment_on(workload, body(workload))

  defp comment_on(workload, text),
    do: ok(Tracker.comment_on_ticket(workload.repository, workload.ticket_number, text))

  # Every write is tried, and the first that failed is what is returned.
  defp first_error(results) do
    case Enum.find(results, &match?({:error, _}, &1)) do
      nil -> :ok
      error -> error
    end
  end

  defp ok(:ok), do: :ok
  defp ok({:error, message}), do: {:error, message}

  defp body(workload) do
    record = workload.record || %{}

    [
      "**Hephaestium:** #{headline(workload.state, revision?(workload), record)}",
      reason(workload, Dashboard.run_link(workload)),
      question(workload.state, workload, record),
      account(workload),
      diagnosis_section(workload),
      time_section(workload, record),
      pull_request(record),
      cost_section(record),
      spend_section(workload)
    ]
    |> Enum.reject(&is_nil/1)
    |> Enum.join("\n\n")
  end

  # A revision that changed only the pull request's description pushed no commit, and says
  # so: the branch, and the approvals and checks on it, are as they were.
  defp headline("completed", true, %{"pullRequest" => %{"nothingPushed" => true}}),
    do: "a revision completed and updated the pull request's description; nothing was pushed."

  defp headline("completed", true, _),
    do: "a revision completed and pushed to the pull request's branch."

  defp headline("completed", _, _), do: "the workload completed and opened a pull request."
  defp headline("failed", true, _), do: "the revision failed."
  defp headline("failed", _, _), do: "the workload failed."
  defp headline("timed_out", true, _), do: "the revision timed out."
  defp headline("timed_out", _, _), do: "the workload timed out."
  defp headline("blocked", _, _), do: "the workload is blocked."
  defp headline("cancelled", _, _), do: "the workload was cancelled."
  defp headline(other, _, _), do: "the workload is #{other}."

  defp revision?(%Workload{workload: %{"revision" => _}}), do: true
  defp revision?(_), do: false

  # A revision says what its agent found and did, in the agent's words: a person reading
  # the ticket should not have to look in the run's events. So does a first run that ended
  # without a pull request (it failed, timed out or was cancelled), because what its agent
  # learned, that it could not reproduce the bug and what to look at next, is what the person
  # who approved the ticket needs to act on. A first run that completed has its account on its
  # pull request. A run that stopped to ask has its question instead, quoted as data as the
  # account is, because the agent wrote it.
  #
  # What an agent wrote is public once it is on a ticket, so when the dashboard's address is
  # configured the ticket points to the run there instead, and the words are read behind the
  # login. With no address there is nothing to point to and the words stay on the ticket.
  defp account(%Workload{state: state} = workload) when state != "blocked" do
    if revision?(workload) or state != "completed" do
      Account.public_section(workload)
    end
  end

  defp account(_workload), do: nil

  # What stopped the run, as its diagnosis read it: an agent's text, so it follows the rule
  # for the account.
  defp diagnosis_section(workload) do
    with said when is_binary(said) <- Diagnoses.said(workload),
         nil <- Dashboard.run_link(workload) do
      "What stopped it, as a short reading of the run says:\n\n" <> Account.block(said)
    else
      _ -> nil
    end
  end

  # Where a run that did not complete spent its time, from the record the executor kept. The
  # commands are text an agent wrote, so they are shown as data, as its account is: cleaned,
  # cut to what a comment holds and fenced. A record without the field has nothing to show.
  #
  # The commands are what an agent ran, and a ticket is public, so when the dashboard's address
  # is configured the ticket shows only the time by kind and points to the commands there,
  # behind the login.
  defp time_section(%Workload{state: state} = workload, %{"timeSpent" => %{} = spent})
       when is_failed(state) do
    kinds =
      for %{"kind" => kind, "ms" => ms} <- spent["byKind"] || [] do
        "#{kind} #{duration(ms)}"
      end

    by_kind = kinds != [] && "By kind of work: " <> Enum.join(kinds, ", ")

    case Dashboard.run_link(workload) do
      nil ->
        lines =
          Enum.reject(
            [
              by_kind,
              call_lines("Longest calls", spent["longest"]),
              call_lines("Calls that never returned", spent["unreturned"]),
              repeated_lines(spent["repeatedCommands"])
            ],
            &(&1 in [nil, false, ""])
          )

        case lines do
          [] -> nil
          _ -> "Where the time went:\n\n" <> Account.block(Enum.join(lines, "\n"))
        end

      link ->
        if by_kind do
          "Where the time went:\n\n#{Account.block(by_kind)}\n\nThe commands are read, signed in, on the dashboard: #{link}"
        end
    end
  end

  defp time_section(_, _), do: nil

  defp call_lines(_label, calls) when calls in [nil, []], do: nil

  defp call_lines(label, calls) do
    label <>
      ":\n" <>
      Enum.map_join(calls, "\n", fn call ->
        "  #{duration(call["ms"])}  #{call["name"]}: #{one_line(call["command"])}"
      end)
  end

  defp repeated_lines(commands) when commands in [nil, []], do: nil

  defp repeated_lines(commands) do
    "Commands run more than twice:\n" <>
      Enum.map_join(commands, "\n", fn c ->
        "  #{one_line(c["command"])} (#{c["times"]} times)"
      end)
  end

  defp one_line(text),
    do: text |> to_string() |> String.replace(~r/\s+/, " ") |> String.slice(0, 200)

  # Milliseconds as the proto's JSON gives them, a number or a string of digits.
  defp duration(ms) do
    seconds =
      case ms do
        n when is_integer(n) -> div(n, 1000)
        n when is_binary(n) -> n |> String.to_integer() |> div(1000)
        _ -> 0
      end

    case {div(seconds, 3600), div(rem(seconds, 3600), 60), rem(seconds, 60)} do
      {0, 0, s} -> "#{s}s"
      {0, m, s} -> "#{m}m #{s}s"
      {h, m, s} -> "#{h}h #{m}m #{s}s"
    end
  end

  defp reason(%{reason: reason} = workload, link) when reason not in [nil, ""] do
    # With the dashboard, only which kind of thing it was: the words are read there.
    if link, do: "Why: #{Dashboard.reason_class(workload)}", else: "Why: #{reason}"
  end

  defp reason(_, _), do: nil

  defp question("blocked", workload, record) do
    case record["question"] do
      question when question not in [nil, ""] ->
        case Dashboard.run_link(workload) do
          nil ->
            "A question for you:\n\n#{Account.block(question)}\n\nAnswer it in the form on the dashboard, under the question, signed in: an answer written as a comment on this ticket is not read by the agent. Applying `#{@ready}` again without answering asks it again."

          link ->
            "The agent has a question for you. Read it, signed in, on the dashboard: #{link}\n\nAnswer it there, in the form under the question: an answer written as a comment on this ticket is not read by the agent. Sending it applies `#{@ready}` for you and starts a new workload."
        end

      _ ->
        "Apply `#{@ready}` again to start a new workload."
    end
  end

  defp question(_, _, _), do: nil

  defp pull_request(%{"pullRequest" => %{"url" => url}}) when is_binary(url),
    do: "Pull request: #{url}"

  defp pull_request(_), do: nil

  @doc """
  What the ticket has spent, as the status comment says it: over all its workloads and by kind
  of step, and for a ticket under an epic, what the epic has spent over its tickets. It reads
  the ledger, which has the run that just ended, since a record is kept before the ticket is
  told. Units are never added to each other. Nothing when nothing was spent.
  """
  @spec spend_section(%Workload{}) :: String.t() | nil
  def spend_section(%Workload{repository: repository, ticket_number: number} = workload) do
    ticket = Spend.ticket(repository, number)

    if ticket.totals == %{} do
      nil
    else
      [
        "Spent on this ticket so far: #{Amounts.describe(ticket.totals)} across #{Text.count(ticket.workloads, "workload")}.",
        kinds(ticket.by_kind),
        epic_spend(repository, workload)
      ]
      |> Enum.reject(&is_nil/1)
      |> Enum.join("\n")
    end
  end

  defp kinds(by_kind) do
    parts =
      for {kind, label} <- Spend.kinds(),
          totals = by_kind[kind],
          totals not in [nil, %{}],
          do: "#{label} #{Amounts.describe(totals, " and ")}"

    if parts == [], do: nil, else: "By kind of step: " <> Enum.join(parts, ", ")
  end

  defp epic_spend(repository, %Workload{workload: %{"ticket" => %{"parent" => parent}}}) do
    with {epic, ""} when epic > 0 <- Integer.parse(to_string(parent)),
         %{totals: totals} = rollup when totals != %{} <- Spend.epic(repository, epic) do
      "Its epic ##{epic} has spent #{Amounts.describe(totals)} across #{Text.count(length(rollup.tickets), "ticket")} so far."
    else
      _ -> nil
    end
  end

  defp epic_spend(_repository, _workload), do: nil

  @doc """
  What a run spent, as the status comment says it: the total, and for a run that read its own
  change under lenses, what each kind of agent it started spent, so that what went on reading
  can be told apart from what went on the work. Units are never added to each other.
  """
  @spec cost_section(map()) :: String.t() | nil
  def cost_section(record) do
    case {cost(record), breakdown(record["steps"])} do
      {nil, _} -> nil
      {total, nil} -> total
      {total, parts} -> total <> "\n" <> parts
    end
  end

  @step_kinds [
    {"KIND_IMPLEMENTATION", "the implementation"},
    {"KIND_REVIEW", "reading under lenses"},
    {"KIND_REVISION", "fixing what they found"},
    {"KIND_DIAGNOSIS", "saying what stopped it"}
  ]

  defp breakdown(steps) when is_list(steps) do
    parts =
      for {kind, label} <- @step_kinds,
          spent = spent_by(steps, kind),
          spent != [] do
        "#{label} #{Enum.join(spent, " and ")}"
      end

    if parts == [], do: nil, else: "Of that: " <> Enum.join(parts, ", ")
  end

  defp breakdown(_), do: nil

  # What the steps of one kind spent, in each unit on its own.
  defp spent_by(steps, kind) do
    steps
    |> Enum.filter(&(&1["kind"] == kind))
    |> Enum.flat_map(&(&1["costs"] || []))
    |> Enum.group_by(& &1["unit"], & &1["amount"])
    |> Enum.sort_by(fn {unit, _} -> Enum.find_index(@units, &(&1 == unit)) || length(@units) end)
    |> Enum.map(fn {unit, amounts} ->
      cost_part(%{"unit" => unit, "amount" => amounts |> Enum.filter(&is_number/1) |> Enum.sum()})
    end)
    |> Enum.reject(&is_nil/1)
  end

  defp cost(record) do
    parts =
      for total <- record["costs"] || [], part = cost_part(total), part != nil, do: part

    if parts == [], do: nil, else: "Cost, as the runtime reported it: #{Enum.join(parts, ", ")}"
  end

  defp cost_part(%{"unit" => "COST_UNIT_" <> unit, "amount" => amount}) when is_number(amount),
    do: Amounts.format(String.downcase(unit), amount)

  defp cost_part(_), do: nil
end
