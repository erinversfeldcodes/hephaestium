defmodule ControlPlane.Settle do
  @moduledoc """
  Done means green: a ticket whose workload completed is not done until every check
  on its pull request is green, whether or not the ruleset requires it (ADR 0024).

  For each completed workload with a pull request whose ticket is not yet settled,
  this reads the pull request, the checks the base branch's ruleset requires, and
  the check runs on the pull request's head commit:

    * merged: done. Closed without merging: abandoned.
    * any check ended as anything but success, skipped or neutral: failed, naming
      it. A failure is not waited on while others still run.
    * every check ended well, and every required one has appeared: done. So has every
      check a gate was left to (ADR 0028): the workspace could not run the gate, the
      repository says that check runs the same work, and the ticket is not done on
      the strength of a gate nobody ran.
    * anything else (a check still running or not yet seen, no checks at all, or
      GitHub unable to say) waits, and nothing is written: unknown is never green.

  Only the newest run of a check counts, because a cancelled duplicate run leaves a
  failed run of the same name behind. While any run on the commit is still live, a
  cancelled check is waited on, not failed or re-run: the live run may be the one that
  superseded it. The ticket is marked settled only once its
  labels and comment were written; if they could not be, it is tried again.
  """

  require Logger

  alias ControlPlane.{
    Account,
    AimCheck,
    AppMemory,
    Backpressure,
    Check,
    CodeHost,
    Diagnoses,
    EarlierAttempts,
    Evaluations,
    Finding,
    HandOver,
    Leases,
    LogExcerpt,
    PullRequests,
    ReviewApproval,
    Reviews,
    Scheduling,
    SettleAnnouncement,
    StandingFindings,
    Tickets,
    Tracker,
    Workload,
    WorkloadView,
    Workloads,
    Config
  }

  @good ["success", "skipped", "neutral"]

  @repeated "the same error again after a revision for it, so a person is asked"

  @doc "Look at every workload awaiting settlement. Returns what became of each."
  @spec run() :: [%{workload_id: String.t(), result: term()}]
  def run do
    open_pending()

    # Each is read in full when its turn comes, and not when they were listed.
    for slim <- Workloads.awaiting_settlement_listed(), workload <- Workloads.in_full([slim]) do
      %{workload_id: workload.id, result: settle_safely(workload)}
    end
  end

  @doc """
  Open the pull request of each workload that ended with its branch pushed and no pull request
  open. A workload whose pull request still cannot be opened stays as it is and is tried at
  the next pass. Returns what became of each.
  """
  @spec open_pending() :: [%{workload_id: String.t(), result: term()}]
  def open_pending do
    for workload <- Workloads.awaiting_pull_request() do
      %{workload_id: workload.id, result: open_safely(workload)}
    end
  end

  @doc """
  Open the pull request of one workload whose branch is pushed: `:ok` when it is open,
  `:not_waiting` when it is not waiting or another pass has it, else why it could not be.
  """
  @spec open_pushed(%Workload{}) :: :ok | :not_waiting | {:error, String.t()}
  def open_pushed(%Workload{} = workload), do: open_safely(workload)

  defp open_safely(workload) do
    case Workloads.finish_pushed(workload.id, &open_pull_request/1) do
      :ok ->
        # The run's ending said nothing to the ticket while the pull request was not open; now
        # that it is, the ticket is told as for any run that completed.
        Tickets.ended(Workloads.get(workload.id))
        :ok

      {:error, message} ->
        # Said each pass, so that a refusal which repeats is seen and not only retried.
        Logger.error("could not open the pull request of #{workload.id}: #{message}")
        {:error, message}

      :not_waiting ->
        :not_waiting
    end
  rescue
    exception ->
      message =
        "could not open the pull request of #{workload.id}: " <> Exception.message(exception)

      Logger.error(message)
      {:error, message}
  end

  defp open_pull_request(%Workload{record: %{"pushedBranch" => %{"branch" => branch} = kept}} = w)
       when is_binary(branch) and branch != "" do
    base = WorkloadView.base_branch(w) || "main"

    with {:ok, %{url: url, number: number}} <-
           CodeHost.open_change(
             w.repository,
             branch,
             base,
             kept["title"] || branch,
             kept["body"] || ""
           ) do
      {:ok, %{"url" => url, "number" => number, "headBranch" => branch}}
    end
  end

  defp open_pull_request(_workload), do: {:error, "the record keeps no pushed branch"}

  @doc """
  Settle one workload, if it still awaits settlement: what `run/0` does for each, for the one a
  webhook named. It is read again here, so a delivery that arrives after the workload was
  settled, or twice, does nothing.
  """
  @spec one(%Workload{} | nil) :: term()
  def one(%Workload{id: id}) do
    case Workloads.get(id) do
      %Workload{state: "completed", settled_at: nil, record: %{"pullRequest" => %{"url" => url}}} =
          workload
      when is_binary(url) ->
        # An executor that still holds the workload has not been let go: nothing settles yet.
        if Workloads.lease_held?(id), do: :not_awaiting, else: settle_safely(workload)

      _ ->
        :not_awaiting
    end
  end

  def one(nil), do: :gone

  # One workload that cannot be settled is that workload's result and nothing more: the
  # others behind it are still settled, and the job does not crash for every ticket
  # because of one. The failure is logged, and the workload is looked at again next time.
  defp settle_safely(workload) do
    result = settle(workload)

    ControlPlane.TraceEvents.note(
      workload.repository,
      :ticket,
      workload.ticket_number,
      "settle",
      %{"result" => said(result)}
    )

    result
  rescue
    exception ->
      Backpressure.failed(exception)
      message = "could not settle #{workload.id}: " <> Exception.message(exception)
      Logger.error(message)
      {:error, message}
  end

  # What a pass came to, in the words the ticket's trace shows. A pass that finds what the last
  # found is not kept again (see `ControlPlane.TraceEvents`).
  defp said({:waiting, reason}), do: "waiting: " <> to_string(reason)
  defp said({:error, message}), do: "error: " <> String.slice(to_string(message), 0, 200)
  defp said(result) when is_atom(result), do: Atom.to_string(result)
  defp said(result), do: result |> inspect() |> String.slice(0, 200)

  @doc """
  Settle the workloads of a ticket whose newest workload has ended when the ticket has closed or
  its pull request has merged or closed: nothing is left for a person to do on it, so the board
  must not ask. A ticket that is still open with nothing restarted is left, and a ticket the
  tracker cannot be read for is looked at again next time.
  """
  @spec closed_tickets() :: [%{ticket: {String.t(), integer()}, result: term()}]
  def closed_tickets do
    repositories = ControlPlane.Intake.repositories()
    cancel_called_off(repositories)
    ended = Workloads.unsettled_ended(repositories)
    pulls = PullRequests.for_tickets(ended)
    # A merged pull request ends the work, save where what was merged has been judged and a
    # person has the verdict to read: that ends when the ticket closes.
    judged = Workloads.being_judged(ended)

    results =
      for ticket <- ended do
        pull = pulls[ticket]

        result =
          if pull && pull.state in ["merged", "closed"] && ticket not in judged,
            do: :pull_request_ended,
            else: ticket_state(ticket)

        if result in [:pull_request_ended, :ticket_closed], do: finished_with(ticket, result)

        %{ticket: ticket, result: result}
      end

    results ++ closed_unheard(repositories, MapSet.new(ended))
  end

  # The backstop for a lost delivery of a close: each ticket counted as open with nothing
  # waiting or running is asked about, or it would count against the limit for ever.
  defp closed_unheard(repositories, asked) do
    open =
      for {repository, _} = ticket <- Scheduling.open_tickets(),
          repository in repositories,
          ticket not in asked,
          do: ticket

    going = Workloads.under_way(open)

    for ticket <- open, ticket not in going, ticket_state(ticket) == :ticket_closed do
      finished_with(ticket, :ticket_closed)
      %{ticket: ticket, result: :ticket_closed}
    end
  end

  defp finished_with({repository, number}, result) do
    :ok = Workloads.settle_ticket(repository, number)
    if result == :ticket_closed, do: Workloads.close_ticket(repository, number)
  end

  # The backstop for a lost delivery: work still waiting on a ticket that has closed would run
  # for nothing.
  defp cancel_called_off(repositories) do
    for {repository, number} = ticket <- Workloads.queued_tickets(repositories),
        ticket_state(ticket) == :ticket_closed do
      Leases.cancel_queued(repository, number, "the ticket was closed")
      Workloads.close_ticket(repository, number)
    end
  end

  defp ticket_state({repository, number}) do
    case Tracker.ticket(repository, number) do
      {:ok, %{state: :closed}} -> :ticket_closed
      {:ok, _open} -> :open
      {:error, message} -> {:error, message}
    end
  end

  @doc """
  Look again at the pull requests that were settled while they waited for a person, and whose
  branch has since fallen behind its base. A pull request is settled when its checks are green,
  and then it waits for a review or a merge while the base branch moves on; settled, nothing
  looked at it again, so it went stale unseen. One that is open, behind, still green and has a
  revision left, and whose base gained something, is made awaiting settlement again, so the next
  pass brings the base in as it would have before it was settled. A pull request that is not
  green is left, because looking again would announce its failure again.
  """
  @spec stale() :: [%{workload_id: String.t(), result: :unsettled}]
  def stale, do: Enum.flat_map(settled_since(), &keep_current_in_full/1)

  @doc "`stale/0` for the pull requests of one repository, which is what a push to its base moves."
  @spec stale(String.t()) :: [%{workload_id: String.t(), result: :unsettled}]
  def stale(repository),
    do:
      for(
        w <- settled_since(),
        w.repository == repository,
        result <- keep_current_in_full(w),
        do: result
      )

  # Listed without their documents, each is read in full as its turn comes and not before, so a
  # push to a base branch does not hold the documents of every settled pull request at once.
  defp keep_current_in_full(slim),
    do: slim |> List.wrap() |> Workloads.in_full() |> Enum.flat_map(&keep_current/1)

  @doc "`stale/0` for one settled workload: it is made awaiting again if its base has moved on."
  @spec keep_current(%Workload{}) :: [%{workload_id: String.t(), result: :unsettled}]
  def keep_current(%Workload{} = workload) do
    if stale?(workload) do
      Workloads.unsettle(workload.id)
      [%{workload_id: workload.id, result: :unsettled}]
    else
      []
    end
  end

  defp settled_since,
    do: Workloads.settled_pull_requests(Workloads.fortnight_before(DateTime.utc_now()), [])

  defp stale?(workload) do
    with {:ok, number} <- Workloads.pull_request_number(workload),
         {:ok, %{state: :open, mergeability: :behind} = pull} <-
           CodeHost.change(workload.repository, number),
         {:ok, :done} <- verdict(workload, pull, number),
         :yes <- revisable(workload, {pull, number}),
         {:ok, %{"commits" => [_ | _]}} <- base_moved(workload, pull, number) do
      true
    else
      _ -> false
    end
  rescue
    exception ->
      Logger.error(
        "could not look for a stale pull request of #{workload.id}: " <>
          Exception.message(exception)
      )

      false
  end

  defp settle(workload) do
    with {:ok, number} <- Workloads.pull_request_number(workload),
         {:ok, pull} <- CodeHost.change(workload.repository, number) do
      case landed_elsewhere(workload, pull, number) do
        {:landed, landing} -> end_landed(workload, pull, number, landing)
        :no -> settle_pull(workload, pull, number)
      end
    else
      {:error, reason} -> {:waiting, to_string(reason)}
    end
  end

  defp settle_pull(workload, pull, number) do
    with {:ok, verdict} <- conflicted(workload, pull, number),
         {:ok, verdict} <- read_logs(workload, verdict),
         :ok <- AimCheck.look(workload, pull, number),
         {:ok, verdict} <- behind(workload, pull, number, verdict),
         {:ok, verdict, notes} <- reviews(workload, pull, number, verdict),
         {:ok, verdict} <- merge(workload, pull, number, verdict),
         notes = with_left_to_ci(workload, pull, verdict, notes),
         :ok <- announce(workload, pull, number, verdict, notes),
         :ok <- evaluate(workload, pull, verdict) do
      outcome(workload, verdict)
    else
      {:error, reason} -> {:waiting, to_string(reason)}
      {:waiting, reason} -> {:waiting, reason}
    end
  end

  # A pull request of the runtime's own that changes nothing against its base, with commits landed
  # on that base since the ticket's first run, has had its change made there by another pull
  # request or a person's commit: the ticket's goal is met by another change. Nothing else is read
  # as that. A diff that is not empty, one that cannot be read, a branch that is not the runtime's
  # and a base that gained nothing all leave the pull request to be settled as it always was, and
  # whether the goal is truly met is the goal judge's to say afterwards, as for any merged ticket.
  defp landed_elsewhere(workload, %{state: :open, merged: false} = pull, number) do
    with true <- owned?(workload, pull),
         {:ok, []} <- CodeHost.change_files(workload.repository, number, pages: :first),
         [_ | _] = landing <- landed_commits(workload) do
      {:landed, landing}
    else
      _ -> :no
    end
  end

  defp landed_elsewhere(_workload, _pull, _number), do: :no

  # What the base gained since the ticket's first run began, newest first and without merges,
  # each with the pull request its subject names (`(#102)`) where it names one.
  @landed_listed 5

  defp landed_commits(workload) do
    since =
      workload.repository
      |> Workloads.for_ticket(workload.ticket_number)
      |> Enum.map(& &1.inserted_at)
      |> Enum.min(DateTime, fn -> workload.inserted_at end)

    case CodeHost.recent_commits(workload.repository, since) do
      {:ok, commits} ->
        commits
        |> Enum.reject(&(length(&1.parents) > 1))
        |> Enum.take(@landed_listed)
        |> Enum.map(fn %{sha: sha, message: message} ->
          subject = message |> String.split("\n", parts: 2) |> hd() |> String.slice(0, 200)
          %{"sha" => sha, "subject" => subject, "pullRequest" => landing_pull(subject)}
        end)

      {:error, _} ->
        []
    end
  end

  defp landing_pull(subject) do
    case Regex.run(~r/\(#(\d+)\)\s*$/, subject) do
      [_, number] -> String.to_integer(number)
      _ -> nil
    end
  end

  # The ticket is done by what landed: its own pull request is closed with the reason, the landing
  # is kept on the run so the figures count it as met by another change, the ticket is told, and
  # the goal judge is asked as for a merged ticket. The claim is for the head, so two passes say
  # it once; it is given up if anything could not be written, and the pass is tried again.
  defp end_landed(workload, pull, number, landing) do
    repository = workload.repository
    n = String.to_integer(to_string(number))
    sha = pull.head_sha || ""

    if SettleAnnouncement.claim(repository, n, sha, "landed") do
      with :ok <- Workloads.keep_landed_elsewhere(workload.id, %{"commits" => landing}),
           :ok <- landed_comment(repository, number, landing),
           :ok <- CodeHost.close_change(repository, number),
           :ok <- Tickets.settled(workload, {:landed_elsewhere, landing}) do
        evaluate_landed(workload)
        finish(workload, {:landed_elsewhere, landing})
      else
        {:error, message} ->
          SettleAnnouncement.release(repository, n, sha, "landed")
          {:waiting, "could not end the ticket as already done: #{message}"}
      end
    else
      finish(workload, {:landed_elsewhere, landing})
    end
  end

  defp landed_comment(repository, number, landing) do
    text =
      "**Hephaestium:** closing this pull request. It changes nothing against the base now: the " <>
        "change it makes landed there through #{Tickets.landing_names(landing)}, so the ticket's " <>
        "goal is met by another change and this pull request is not needed. A person who " <>
        "disagrees can reopen it."

    case CodeHost.comment_on_change(repository, number, text) do
      {:error, message} -> {:error, message}
      _ -> :ok
    end
  end

  # The goal is judged as a merged ticket's is, where the repository opted in. A judgement that
  # could not be started is logged and never undoes the ending.
  defp evaluate_landed(workload) do
    case Evaluations.after_merge(workload, nil, :landed_elsewhere) do
      {:started, id} ->
        Logger.info("started evaluation #{id} of ticket #{workload.ticket_number}")

      {:skipped, reason} ->
        Logger.info("no evaluation of ticket #{workload.ticket_number}: #{inspect(reason)}")
    end
  rescue
    exception ->
      Logger.error(
        "could not start an evaluation of ticket #{workload.ticket_number}: " <>
          Exception.message(exception)
      )
  end

  # A pull request that has merged, for a repository that opted in, is followed by a
  # judgement of whether its ticket's goal is met, if the ticket is still open. It is made
  # once, because the ticket is settled once, and it never undoes the settling: a judgement
  # that could not be started is logged, and the ticket is not settled again for it.
  defp evaluate(workload, pull, verdict) do
    if merged?(pull, verdict) do
      case Evaluations.after_merge(workload) do
        {:started, id} ->
          Logger.info("started evaluation #{id} of ticket #{workload.ticket_number}")

        {:skipped, reason} ->
          Logger.info("no evaluation of ticket #{workload.ticket_number}: #{inspect(reason)}")
      end
    end

    :ok
  rescue
    exception ->
      Logger.error(
        "could not start an evaluation of ticket #{workload.ticket_number}: " <>
          Exception.message(exception)
      )

      :ok
  end

  defp merged?(%{merged: true}, _verdict), do: true
  defp merged?(_pull, {:done, :merged}), do: true
  defp merged?(_pull, _verdict), do: false

  # What is written to the ticket is written once for a head commit and a state, whichever
  # workload or delivery got here: a ticket keeps a workload for every attempt, and a CI run's
  # jobs finish one after another, each delivery looking at the same pull request. The claim is
  # made before the write, so two at once cannot both write, and given up if the write fails, so
  # it is tried again. A revision or a re-run writes nothing of this kind and is not claimed.
  defp announce(workload, pull, number, verdict, notes) do
    case claim_state(verdict) do
      nil ->
        act(workload, verdict, notes)

      state ->
        repository = workload.repository
        n = String.to_integer(to_string(number))
        sha = pull.head_sha || ""

        if SettleAnnouncement.claim(repository, n, sha, state) do
          verdict = naming_required(workload, pull, verdict)

          with {:error, _} = error <- act(workload, verdict, notes) do
            SettleAnnouncement.release(repository, n, sha, state)
            error
          end
        else
          :ok
        end
    end
  end

  # A failure that includes checks the ruleset does not require is told as such, so the ticket
  # does not say a required check failed of one that is not. Where the ruleset cannot be read the
  # verdict is left as it was.
  defp naming_required(workload, pull, {:failed, names}),
    do: naming_required(workload, pull, {:failed, names, nil})

  defp naming_required(workload, pull, {:failed, names, extra} = verdict) do
    case CodeHost.required_checks(workload.repository, pull.base_ref || "main") do
      {:ok, required} ->
        {mine, other} = Enum.split_with(names, &(&1 in required))

        if other == [],
          do: verdict,
          else: {:failed, names, extra, {:checks, mine, other}}

      _ ->
        verdict
    end
  end

  defp naming_required(_workload, _pull, verdict), do: verdict

  defp claim_state({:rerun, _}), do: nil
  defp claim_state({:revise, _, _, _}), do: nil
  defp claim_state({:revise_review, _, _, _}), do: nil
  defp claim_state(:base_updated), do: nil
  defp claim_state({:revise_conflict, _, _, _}), do: nil
  defp claim_state({:conflicted, _}), do: "conflicted"
  defp claim_state({:blocked, _names, _text}), do: "blocked"
  defp claim_state(:done), do: "done"
  defp claim_state({:done, _}), do: "done"
  defp claim_state(:abandoned), do: "abandoned"
  defp claim_state({:failed, _names, _extra, :review}), do: "review_failed"
  defp claim_state({:failed, _names}), do: "failed"
  defp claim_state({:failed, _names, _extra}), do: "failed"

  defp outcome(_workload, {:rerun, _} = verdict), do: {:waiting, rerun_message(verdict)}
  defp outcome(workload, {:revise, _, _, _}), do: {:revising, attempt(workload) + 1}
  defp outcome(workload, {:revise_review, _, _, _}), do: {:revising, attempt(workload) + 1}

  defp outcome(_workload, :base_updated),
    do: {:waiting, "the base was brought into the branch; the checks run on the new head"}

  defp outcome(workload, {:revise_conflict, _, _, _}), do: {:revising, attempt(workload) + 1}

  defp outcome(workload, {:failed, names, extra, :review}),
    do: finish(workload, {:failed, names, extra})

  # What is handed to a person is kept on the workload for them to answer on the dashboard,
  # also when the same head was announced before, so that a ticket settled with a hand-over is
  # never one that needs nobody. Anything else settled clears what an earlier pass handed over.
  defp outcome(workload, {:blocked, names, text} = verdict) do
    :ok = Workloads.keep_hand_over(workload.id, names, text)
    finish(workload, verdict)
  end

  defp outcome(workload, verdict) do
    if workload.hand_over, do: :ok = Workloads.keep_hand_over(workload.id, nil, nil)
    finish(workload, verdict)
  end

  # A pull request whose checks are all green, or that is handed to a person (see
  # `brought_in_first?/3`), but whose branch is behind its base has the base
  # merged into it by the host, with no agent run and no revision, before it is reviewed,
  # because the reviews would be of a head that is about to change. Only a branch the runtime
  # made, in this repository, and with no revision needed (a conflict is revised, and
  # that needs one): anything else is settled as it always was. A conflict that GitHub reports
  # while the pull request is still marked behind is revised in `act/3`. A conflict it marks
  # is handled before this, in `conflicted/3`, because it has to be answered whether or not
  # any check exists.
  defp behind(workload, %{state: :open, mergeability: :behind} = pull, number, verdict)
       when verdict == :done or is_tuple(verdict) do
    if owned?(workload, pull) and
         (brought_in_first?(workload, pull, verdict) or base_changed_all?(workload, pull, number)) do
      case base_moved(workload, pull, number) do
        {:ok, %{"commits" => [_ | _]} = moved} ->
          update_base(workload, moved, pull, number, verdict)

        {:ok, _nothing_came_in} ->
          {:ok, verdict}

        {:error, reason} ->
          {:error, reason}
      end
    else
      {:ok, verdict}
    end
  end

  defp behind(_workload, _pull, _number, verdict), do: {:ok, verdict}

  # What is handed to a person is brought up to date first, so that what they are asked to merge
  # can be merged under a rule that a branch be current: a green one, one blocked for a decision,
  # and one that failed only on checks the ruleset does not require. A failure of a required
  # check is not handed over to be merged, so updating it would only start its checks again.
  defp brought_in_first?(_workload, _pull, :done), do: true
  defp brought_in_first?(_workload, _pull, {:blocked, _names, _text}), do: true

  defp brought_in_first?(workload, pull, {:failed, names}),
    do: brought_in_first?(workload, pull, {:failed, names, nil})

  defp brought_in_first?(workload, pull, {:failed, names, _extra}) do
    case CodeHost.required_checks(workload.repository, pull.base_ref || "main") do
      {:ok, required} -> Enum.all?(names, &(&1 not in required))
      _ -> false
    end
  end

  defp brought_in_first?(_workload, _pull, _verdict), do: false

  # A failing pull request whose every file the base has changed since is brought up to date even
  # where it would not be handed over to be merged: with the base in, what the pull request still
  # changes is what the base does not already have, and a change that is wholly on the base is
  # seen as one (`landed_elsewhere/3`) and not revised for. Read-only until it says yes.
  defp base_changed_all?(workload, pull, number) do
    with {:ok, [_ | _] = mine} <-
           CodeHost.change_files(workload.repository, number, pages: :first),
         {:ok, %{"overlappingFiles" => theirs}} <- base_moved(workload, pull, number) do
      Enum.all?(mine, &(&1 in theirs))
    else
      _ -> false
    end
  end

  # Only a same-repository branch the runtime made is updated: the runtime owns it.
  defp owned?(workload, pull) do
    Workloads.runtime_branch?(workload, pull.head_ref || "") and
      pull.head_repository == workload.repository
  end

  # The host merges the base into the branch: no workload and no revision. The claim is made
  # before the request, for the head being updated, so two passes at once update once and
  # write one comment; `expected_head_sha` makes the host refuse the second as well. A
  # conflict is revised as any other, and a request that failed is tried again by the next pass.
  defp update_base(workload, moved, pull, number, verdict) do
    repository = workload.repository
    n = String.to_integer(to_string(number))
    sha = pull.head_sha || ""

    if SettleAnnouncement.claim(repository, n, sha, "base_updated") do
      case CodeHost.update_change(repository, number, sha) do
        :ok ->
          with {:error, message} <- Tickets.base_brought_in(workload, moved["commits"]) do
            Logger.error("could not say the base was brought in: #{message}")
          end

          {:ok, :base_updated}

        :stale ->
          {:ok, :base_updated}

        {:conflict, _message} ->
          # The revision has its own budget and guards; keeping the claim would stop a later
          # pass from revising when the revision could not start. With no revision left the
          # pull request is settled as it always was.
          SettleAnnouncement.release(repository, n, sha, "base_updated")

          case revisable(workload, {pull, number}) do
            :yes -> {:ok, {:revise_conflict, moved, pull, number}}
            _ -> {:ok, verdict}
          end

        {:error, message} ->
          SettleAnnouncement.release(repository, n, sha, "base_updated")
          {:error, "could not bring the base in: #{message}"}
      end
    else
      {:ok, :base_updated}
    end
  end

  # GitHub runs no checks on a pull request that conflicts with its base, so waiting for
  # them would be for ever. An open pull request on a branch the runtime made is revised
  # to bring the base in (the executor hands the agent the conflict), told which of the
  # files it changed the base changed too where the host gives them. With no revision
  # left the ticket is told it conflicts. With revisions off, or a pull request that is
  # not the runtime's to revise, is judged by its checks as any other.
  defp conflicted(
         workload,
         %{state: :open, merged: false, mergeability: :conflicted} = pull,
         number
       ) do
    case revisable(workload, {pull, number}) do
      :yes ->
        {:ok, {:revise_conflict, conflict_files(workload, pull, number), pull, number}}

      :exhausted ->
        {:ok, {:conflicted, not_revised(workload, :exhausted)}}

      _off_or_not_ours ->
        verdict(workload, pull, number)
    end
  end

  defp conflicted(workload, pull, number), do: verdict(workload, pull, number)

  # What the host says of the files both sides changed; a read that fails leaves the
  # agent to find the conflict itself, which the revision does anyway.
  defp conflict_files(workload, pull, number) do
    case base_moved(workload, pull, number) do
      {:ok, moved} -> moved
      {:error, _reason} -> %{"commits" => [], "overlappingFiles" => []}
    end
  end

  # What the base gained since the pull request's head, newest first and as short as the
  # agent needs, and which of the files it changed the pull request changes too.
  @moved_commits 50

  defp base_moved(workload, pull, number) do
    sha = pull.head_sha
    base = pull.base_ref || "main"

    with {:ok, compare} <- CodeHost.compare(workload.repository, sha, base),
         {:ok, mine} <- CodeHost.change_files(workload.repository, number, pages: :first) do
      commits =
        compare.commits
        |> Enum.reverse()
        |> Enum.take(@moved_commits)
        |> Enum.map(&commit_line/1)

      theirs = compare.files
      ours = MapSet.new(mine)

      {:ok, %{"commits" => commits, "overlappingFiles" => Enum.filter(theirs, &(&1 in ours))}}
    end
  end

  defp commit_line(%{sha: sha, message: message}) do
    subject = message |> String.split("\n", parts: 2) |> hd() |> String.slice(0, 200)
    "#{String.slice(sha, 0, 7)} #{subject}"
  end

  # A pull request whose checks are all green is reviewed, for the repositories that
  # opted in, and what the verdicts say decides what becomes of it (ADR 0026). A head that
  # differs from a refused one only by merges of the base is not read again until a revision
  # has answered on it: the refused head's blocking findings still stand and it is revised
  # for them. If the
  # reviews cannot be asked for, the ticket waits: it is not done on the strength of
  # checks alone when a review was meant to happen.
  defp reviews(workload, %{state: :open} = pull, number, :done) do
    if Reviews.enabled?(workload.repository) and not pull.merged do
      standing_or_afresh(workload, pull, number)
    else
      {:ok, :done, nil}
    end
  end

  defp reviews(_workload, _pull, _number, verdict), do: {:ok, verdict, nil}

  # A revision of this very head that pushed nothing answered the standing findings in the
  # description, so the lenses read the head, each told what it had found before; without
  # such an answer the findings stand and no lens is asked.
  defp standing_or_afresh(workload, pull, number) do
    if Reviews.revised_without_a_push?(workload, number, pull.head_sha) do
      read_afresh(workload, pull, number)
    else
      case StandingFindings.check(workload, number, pull.head_sha) do
        {:stands, findings} -> reviewed(workload, pull, number, {:standing, findings})
        {:error, message} -> {:waiting, message}
        :none -> read_afresh(workload, pull, number)
      end
    end
  end

  defp read_afresh(workload, pull, number) do
    with {:ok, asked} <- Reviews.request(workload, pull.head_sha, number) do
      sha = pull.head_sha
      reviewed(workload, pull, number, Reviews.assess(workload, number, sha, asked))
    else
      {:error, message} -> {:waiting, "could not ask for reviews: #{message}"}
    end
  end

  # Every lens that blocks approved this commit. Where a review App is configured the
  # pull request is approved on GitHub too, so GitHub's own rule is met, and this pass
  # waits: the pull request it read says it is blocked until the approval is counted, and
  # the next pass reads it again before anything is merged.
  defp reviewed(workload, pull, number, {:approved, lines}) do
    notes = "Reviews:\n" <> Enum.join(lines, "\n")

    case ReviewApproval.ensure(workload.repository, number, pull.head_sha, lines) do
      :disabled -> {:ok, :done, notes}
      :approved -> {:ok, :done, notes}
      :submitted -> {:waiting, "approved on GitHub by the review App; waiting for it to count"}
      {:error, message} -> {:waiting, "could not approve on GitHub: #{message}"}
    end
  end

  # Nothing blocks, but a lens that is below its calibration threshold says approved: that is
  # no approval from it alone. The review App is not asked to approve and nothing is merged;
  # a person reads the lenses' verdicts and approves on the code host.
  defp reviewed(_workload, _pull, _number, {:person_must_approve, lines}),
    do:
      {:waiting,
       "a lens is below its calibration threshold, so a person must approve:\n" <>
         Enum.join(lines, "\n")}

  defp reviewed(_workload, _pull, _number, {:pending, lenses}),
    do: {:waiting, "waiting for reviews: #{Enum.join(lenses, ", ")}"}

  defp reviewed(_workload, _pull, _number, {:blocked, reasons}) do
    lenses = Enum.map(reasons, &elem(&1, 0))
    lines = for {lens, why} <- reasons, do: "- #{lens}: #{why}. That is no approval."
    {:ok, {:failed, lenses, Enum.join(lines, "\n"), :review}, nil}
  end

  # A verdict given now, after whatever revision was made, so one that raises what the
  # revision was made for is the same failure met again. A finding is the same when the same
  # lens raises it under the same title: what it says of it is written afresh by each reading.
  defp reviewed(workload, pull, number, {:revise, findings}) do
    same =
      for %{lens: lens, finding: finding} <- findings, do: {finding_name(lens, finding), nil}

    why = revisable(workload, {pull, number})
    why = if why == :yes and repeated?(workload, same), do: {:no, @repeated}, else: why
    revise_for(workload, pull, number, findings, why)
  end

  # Findings that stand on a head which only merged the base were not looked for again since
  # the revision, so they are not a failure met twice.
  defp reviewed(workload, pull, number, {:standing, findings}),
    do: revise_for(workload, pull, number, findings, revisable(workload, {pull, number}))

  defp revise_for(_workload, pull, number, findings, :yes),
    do: {:ok, {:revise_review, findings, pull, number}, nil}

  defp revise_for(workload, _pull, _number, findings, why) do
    lenses = findings |> Enum.map(& &1.lens) |> Enum.uniq()

    where = {workload.repository, workload.ticket_number}

    {:ok,
     {:failed, lenses, not_revised(workload, why) <> "\n\n" <> found(findings, where), :review},
     nil}
  end

  @doc false
  # What held a pull request back, for the ticket. The findings are the lenses' words about the
  # code, so where the dashboard holds them the ticket says how many and where to read them.
  def found(findings, {repository, number}) do
    case ControlPlane.Dashboard.ticket_link(repository, number) do
      nil ->
        Enum.map_join(findings, "\n", fn %{lens: lens, finding: finding} ->
          "- #{lens} [#{finding["severity"]}] #{finding["title"]}: #{finding["evidence"]}" <>
            if(finding["revision"], do: " Revise: #{finding["revision"]}", else: "")
        end)

      link ->
        "#{length(findings)} blocking #{if length(findings) == 1, do: "finding", else: "findings"}. Read them, signed in, on the dashboard: #{link}"
    end
  end

  @doc false
  # How one revision ended, for the ticket: in the executor's words, or, where the dashboard holds
  # them, only as which kind it was.
  def revision_line(state, reason, index) do
    what =
      cond do
        ControlPlane.Dashboard.url() ->
          state

        reason in [nil, ""] ->
          state

        true ->
          "#{state}: #{reason}"
      end

    "revision #{index}: #{what}"
  end

  # What stands between a lens and the title of its finding in the name a finding is kept under,
  # which is also how a finding is told from a check by name alone.
  @finding_marker " review: "

  defp finding_name(lens, finding), do: "#{lens}#{@finding_marker}#{finding["title"]}"

  # Whether the run settled here was itself a revision for exactly these failures, which
  # another revision would only try again. A person who has re-approved the ticket since that
  # revision was made has asked for a fresh try.
  defp repeated?(%{workload: %{"revision" => %{"failures" => [_ | _] = before}}} = workload, now) do
    not resumed_since?(workload) and
      MapSet.new(before, &signature(&1["name"], &1["excerpt"])) ==
        MapSet.new(now, fn {name, text} -> signature(name, text) end)
  end

  defp repeated?(_workload, _now), do: false

  defp resumed_since?(%{resumed_for: %DateTime{} = resumed, inserted_at: made}),
    do: DateTime.after?(resumed, made)

  defp resumed_since?(_), do: false

  # A check's error, with what differs between two runs of one failure taken out: colour codes,
  # and every run of digits, which covers times, durations, seeds, process ids and line
  # numbers. A finding is told by its name alone.
  defp signature(name, text) do
    if String.contains?(name, @finding_marker) do
      {name, nil}
    else
      {name,
       text |> to_string() |> strip_colours() |> String.replace(~r/\d+/, "#") |> String.trim()}
    end
  end

  defp not_revised(_workload, :off), do: "It was not revised: revisions are off."
  defp not_revised(_workload, {:no, reason}), do: "It was not revised: #{reason}."

  defp not_revised(workload, :exhausted) do
    "It was not revised again: revisions made #{used(workload)} of #{revisions()}."
  end

  # Merging a pull request whose every check is green, for the repositories that
  # opted in (`HEPH_AUTOMERGE`). It is never a bypass: GitHub's own account of the pull
  # request has to be `clean`, which it is only when the repository's rules are met
  # (a required review, a branch up to date), because an account that may bypass
  # those rules would otherwise merge a blocked pull request through the API without
  # anyone saying so. Anything else is reported on the ticket and left to a person.
  defp merge(workload, %{state: :open} = pull, number, :done) do
    if automerge?(workload.repository) and not pull.merged do
      merge_open(workload, pull, number)
    else
      {:ok, :done}
    end
  end

  defp merge(_workload, _pull, _number, verdict), do: {:ok, verdict}

  defp merge_open(workload, pull, number) do
    ref = pull.head_ref || ""

    cond do
      pull.mergeability == :unknown ->
        {:waiting, "GitHub has not worked out whether the pull request can be merged"}

      not Workloads.runtime_branch?(workload, ref) ->
        not_merged(
          "it is not a pull request the runtime made (its branch is not the one recorded)"
        )

      pull.head_repository != workload.repository ->
        not_merged("its branch is in another repository")

      pull.mergeability != :clean ->
        not_merged(unmergeable(pull.mergeability))

      true ->
        put_merge(workload, number, pull.head_sha)
    end
  end

  defp put_merge(workload, number, sha) do
    case CodeHost.merge(workload.repository, number, sha) do
      :ok -> {:ok, {:done, :merged}}
      # The code host saying the change cannot be merged (not allowed, conflicting, the
      # head moved) is an answer, to be reported once. Anything else may pass, so it waits.
      {:refused, message} -> not_merged("GitHub refused the merge: #{message}")
      {:error, message} -> {:waiting, "could not merge: #{message}"}
    end
  end

  defp not_merged(reason), do: {:ok, {:done, {:not_merged, reason}}}

  defp unmergeable(:blocked),
    do: "it is blocked: its rules are not met (for example a required review)"

  defp unmergeable(:behind), do: "its branch is behind the base"
  defp unmergeable(:conflicted), do: "it has conflicts with the base"
  defp unmergeable(:draft), do: "it is a draft"
  defp unmergeable({:other, state}), do: "GitHub reports it as #{state}"

  defp finish(workload, verdict) do
    Workloads.settle(workload.id)
    verdict
  end

  defp rerun_message({:rerun, runs}),
    do: "re-running cancelled: #{runs |> Enum.map(&elem(&1, 0)) |> Enum.join(", ")}"

  # A verdict that is a rerun asks GitHub to re-run each cancelled job and counts the
  # ones it accepted; any other verdict is written to the ticket.
  defp act(workload, {:rerun, runs}, _notes) do
    results =
      for {name, id} <- runs do
        case CodeHost.rerun_check(workload.repository, id) do
          :ok ->
            Workloads.count_rerun(workload.id, name)
            :ok

          {:error, message} ->
            {:error, "could not re-run #{name}: #{message}"}
        end
      end

    Enum.find(results, :ok, &match?({:error, _}, &1))
  end

  # A revision: the stored workload again, on the pull request's head, told what is
  # wrong: the checks that failed and what they said, or the blocking findings of the
  # reviews. It is kept, queued and the first workload handed on in one step; the
  # ticket is told afterwards, and a comment that cannot be written does not undo the
  # revision.
  defp act(workload, {:revise, runs, pull, number}, _notes) do
    failures =
      for {name, run, excerpt} <- runs do
        %{
          "name" => name,
          "result" => run.conclusion,
          "excerpt" => HandOver.instructed(workload, excerpt)
        }
      end

    revise(
      workload,
      failures,
      pull,
      number,
      &Tickets.revising/4,
      %{"trigger" => failing_checks(workload, Enum.map(failures, & &1["name"]))}
    )
  end

  defp act(workload, {:revise_review, findings, pull, number}, _notes) do
    failures =
      for %{lens: lens, finding: finding} <- findings do
        %{
          "name" => finding_name(lens, finding),
          "result" => "needs_revision",
          "excerpt" => Finding.text(finding)
        }
      end

    lenses = findings |> Enum.map(& &1.lens) |> Enum.uniq() |> Enum.sort()

    trigger = %{
      "kind" => "review_blocked",
      "lens" => Enum.join(lenses, ", "),
      "findings" => length(findings)
    }

    revise(workload, failures, pull, number, &Tickets.revising_for_review/4, %{
      "trigger" => trigger
    })
  end

  defp act(_workload, :base_updated, _notes), do: :ok

  defp act(workload, {:revise_conflict, moved, pull, number}, _notes) do
    tell = fn workload, _names, attempt, max ->
      Tickets.revising_for_conflict(workload, moved["overlappingFiles"], attempt, max)
    end

    revise(workload, [], pull, number, tell, %{
      "baseMoved" => moved,
      "trigger" => %{"kind" => "base_moved"}
    })
  end

  defp act(workload, verdict, notes), do: write(workload, verdict, notes)

  # Checks went red. When every one that did is a gate the run itself made (its record names the
  # gates it ran), the revision is for the gate, which is the first of them; otherwise for the
  # checks.
  defp failing_checks(workload, names) do
    gates =
      for %{"name" => name} <- List.wrap((workload.record || %{})["gates"]), do: name

    if names != [] and Enum.all?(names, &(&1 in gates)),
      do: %{"kind" => "gate_failed", "gate" => hd(names), "checks" => names},
      else: %{"kind" => "checks_failed", "checks" => names}
  end

  defp revise(workload, failures, pull, number, tell, extra) do
    attempt = attempt(workload) + 1

    # A revision made for a failure is also told when the ticket's aim was not met. One made only
    # because the base moved has no failure to answer, and stays as it is.
    failures =
      if failures == [], do: [], else: failures ++ AimCheck.findings(workload.id, pull.head_sha)

    revision =
      workload.workload
      |> Map.put("id", Ecto.UUID.generate())
      |> put_in(["repository", "baseCommit"], pull.head_sha)
      |> Map.put(
        "revision",
        %{
          "pullRequestNumber" => to_string(number),
          "pullRequestUrl" => "https://github.com/#{workload.repository}/pull/#{number}",
          "branch" => pull.head_ref,
          "attempt" => attempt,
          "failures" => failures
        }
        |> Map.merge(extra)
      )

    # Read as the ticket stands now, not as the first run was given it.
    revision =
      revision
      |> Map.delete("earlierAttempts")
      |> EarlierAttempts.add(workload.repository, workload.ticket_number)
      |> Diagnoses.ask()

    edited = Tickets.unused_edit(workload)

    case Workloads.hand_on(workload, revision, edited) do
      {:ok, _child} ->
        if edited, do: Tickets.edit_not_used(workload, edited)

        tell.(
          workload,
          Enum.map(failures, & &1["name"]),
          attempt - workload.budget_base,
          revisions()
        )

        :ok

      # Another pass, scheduled or from a webhook, decided the same at the same moment: it
      # started the revision and says so.
      {:error, :already_handed_on} ->
        :ok

      {:error, reason} ->
        {:error, "could not start a revision: #{inspect(reason)}"}
    end
  end

  # A refusal leaves the workload completed, so the findings would otherwise reach only the
  # ticket's comment. They are kept on the workload too, for the next attempt to be told.
  defp write(workload, {:failed, names, extra, :review}, _notes) do
    :ok = Workloads.keep_refusal(workload.id, extra)
    write_to(Tickets.settled(workload, {:review_failed, names, extra}))
  end

  defp write(workload, {:failed, _names, _extra, {:checks, _, _}} = verdict, _notes),
    do: write_to(Tickets.settled(workload, verdict))

  defp write(workload, verdict, notes), do: write_to(Tickets.settled(workload, verdict, notes))

  defp write_to(result) do
    case result do
      :ok -> :ok
      {:error, message} -> {:error, "could not write to the ticket: #{message}"}
    end
  end

  defp verdict(_workload, %{merged: true}, _number), do: {:ok, :done}
  defp verdict(_workload, %{state: :closed}, _number), do: {:ok, :abandoned}

  defp verdict(workload, %{head_sha: sha, base_ref: base} = pull, number)
       when not is_nil(sha) and not is_nil(base) do
    with {:ok, required} <- CodeHost.required_checks(workload.repository, base),
         {:ok, runs} <- CodeHost.checks(workload.repository, sha) do
      judge(workload, required, newest(runs), cancelled_suites(runs), {pull, number})
    end
  end

  defp verdict(_workload, _pull, _number), do: {:error, "the pull request has no head and base"}

  # The workflow runs on the commit that GitHub cancelled, as their check suite ids: a run
  # is cancelled when any of its checks ended cancelled. A check with no suite belongs to
  # no known run.
  defp cancelled_suites(runs) do
    for %{conclusion: "cancelled", suite: suite} <- runs,
        suite != nil,
        into: MapSet.new(),
        do: suite
  end

  # The newest run of each name.
  defp newest(runs) do
    runs
    |> Enum.group_by(& &1.name)
    |> Map.new(fn {name, rs} -> {name, Enum.max_by(rs, & &1.id)} end)
  end

  # A revision is told what the failed checks printed, so a log that cannot be read is no
  # basis for one: it is recorded on the ticket with its reason, and the workload is left for
  # the next pass, which is the retry. After the second pass that could not read it the
  # failure is reported, not revised. Nothing sleeps or retries inside a pass.
  @read_passes 2

  defp read_logs(workload, {:revise, real, pull, number}) do
    read = for {name, run} <- real, do: {name, run, read_excerpt(workload, run)}
    unreadable = for {name, run, {:unreadable, why}} <- read, do: {name, run, why}

    if unreadable == [] do
      all = for({name, run, {:ok, text, why, app}} <- read, do: {name, run, text, why, app})

      # A check whose own output blames the machine it ran on is not revised: the agent would
      # change code to answer a fault that is not in it. When every failing check does so, a
      # person is asked to confirm the explanation, unless a person has said it is wrong, when
      # every failing check is revised. The machine that runs the deployed app is the change's,
      # not the environment: it is revised for, with the report the check printed.
      {environmental, mine} =
        if HandOver.wrong?(workload),
          do: {[], all},
          else: Enum.split_with(all, fn {_name, _run, _text, why, _app} -> why != [] end)

      environmental =
        for {name, run, text, why, _app} <- environmental, do: {name, run, text, why}

      apps = for {name, _run, _text, _why, %{} = app} <- mine, into: %{}, do: {name, app}
      stuck = app_not_lowered(workload, apps)

      runs =
        for {name, run, text, _why, app} <- mine,
            do: {name, run, with_app_evidence(workload, pull, name, app, text)}

      failures = for {name, _run, text} <- runs, do: {name, text}

      cond do
        stuck != [] ->
          {:ok, app_memory_blocked(workload, stuck, :not_lowered)}

        runs == [] ->
          {:ok, environment_blocked(environmental)}

        repeated?(workload, failures) ->
          names = failures |> Enum.map(&elem(&1, 0)) |> Enum.sort()
          {:ok, {:failed, names, not_revised(workload, {:no, @repeated})}}

        true ->
          {:ok, {:revise, runs, pull, number}}
      end
    else
      unread_logs = workload.unread_logs || %{}

      passes =
        1 +
          Enum.max(for {_, run, _} <- unreadable, do: Map.get(unread_logs, to_string(run.id), 0))

      for {_, run, _} <- unreadable, do: Workloads.count_unread_log(workload.id, run.id)
      lines = for {name, _run, why} <- unreadable, do: {name, why}
      names = real |> Enum.map(&elem(&1, 0)) |> Enum.sort()

      if passes < @read_passes do
        note_unread(workload, lines, passes)
        {:waiting, "could not read the log of #{Enum.map_join(lines, ", ", &elem(&1, 0))}"}
      else
        {:ok, {:failed, names, unread_text(lines, passes)}}
      end
    end
  end

  defp read_logs(_workload, verdict), do: {:ok, verdict}

  # What the deployed app's machine did is told from what the runner's did by what the check
  # printed and which job ran it: see ControlPlane.AppMemory.

  defp environment_blocked(environmental) do
    names = environmental |> Enum.map(&elem(&1, 0)) |> Enum.sort()

    lines =
      for {name, _run, _text, why} <- Enum.sort(environmental),
          {reason, evidence} <- why do
        "- #{name}: #{reason}: `#{evidence}`"
      end

    {:blocked, names,
     "What these checks printed attributes their failure to the environment they ran in, not to the change, so no revision was made for them:\n" <>
       Enum.join(lines, "\n") <>
       "\n\nA person confirms this explanation, for example by giving the job more memory or running it again on a larger machine, or says it is wrong and the checks are revised."}
  end

  # What the run is told when the deployed app under test ran out of memory: that it is the
  # change's to mend, the report the check printed, the base's last figures where they can be
  # read, and the figures of the revision before where there was one.
  defp with_app_evidence(_workload, _pull, _name, nil, text), do: text

  defp with_app_evidence(workload, pull, name, app, text) do
    earlier =
      case earlier_figures(workload, name) do
        before when before == %{} -> ""
        before -> "\n\nBefore the last revision the figures were: #{show(before)}."
      end

    [
      AppMemory.marker(),
      " ran out of memory or rebooted while the suite ran against it. That is a defect of the change and its product, not of the environment: lower what the app uses under its own suite. ",
      "If the aim cannot be met in the memory the machine has, say what you tried and why in your result. The check printed this report:\n",
      app.report,
      base_memory(workload, pull, name),
      earlier,
      "\n\n--- the check's own log ---\n",
      text
    ]
    |> IO.iodata_to_binary()
  end

  defp base_memory(workload, pull, name) do
    base = pull.base_ref || "main"

    with {:ok, runs} <- CodeHost.checks(workload.repository, base),
         %Check{state: :completed, id: id} <- newest(runs)[name],
         {:ok, log} <- CodeHost.check_log(workload.repository, id),
         figures when figures != %{} <- AppMemory.figures(log) do
      "\n\nOn the base (`#{base}`) the last figures were: #{show(figures)}."
    else
      _ -> ""
    end
  end

  defp show(figures) do
    [rss: "peak VmRSS", hwm: "peak VmHWM", avail: "lowest MemAvailable"]
    |> Enum.filter(fn {key, _} -> Map.has_key?(figures, key) end)
    |> Enum.map_join(", ", fn {key, label} -> "#{label} #{figures[key]} kB" end)
  end

  # The figures of an earlier revision's excerpt for the same check, when it was for the deployed
  # app, unless a person has re-approved the ticket since (a fresh try).
  defp earlier_figures(workload, name) do
    with %{"failures" => [_ | _] = earlier} <- workload.workload["revision"],
         false <- resumed_since?(workload),
         %{"excerpt" => excerpt} when is_binary(excerpt) <-
           Enum.find(earlier, &(&1["name"] == name)),
         true <- String.starts_with?(excerpt, AppMemory.marker()) do
      AppMemory.figures(excerpt)
    else
      _ -> %{}
    end
  end

  defp app_before(workload, real) do
    for {name, _run} <- real,
        figures = earlier_figures(workload, name),
        figures != %{},
        do: {name, figures, figures}
  end

  # The deployed app ran out of memory again after a revision for it, no lower than before.
  defp app_not_lowered(workload, apps) do
    for {name, app} <- apps,
        before = earlier_figures(workload, name),
        before != %{},
        now = AppMemory.figures(app.report),
        not AppMemory.lowered?(before, now),
        do: {name, before, now}
  end

  defp app_memory_blocked(workload, stuck, why) do
    names = stuck |> Enum.map(&elem(&1, 0)) |> Enum.sort()

    lines =
      for {name, before, now} <- Enum.sort(stuck) do
        if before == now,
          do: "- #{name}: the last figures were #{show(before)}",
          else: "- #{name}: before the last revision #{show(before)}; now #{show(now)}"
      end

    reason =
      case why do
        :not_lowered -> "the last revision did not lower the figure"
        :exhausted -> "revisions are used up (#{used(workload)} of #{revisions()})"
        {:no, text} -> "no further revision can be made: #{text}"
        :off -> "revisions are off"
      end

    {:blocked, names,
     "The deployed app under test ran out of memory (or its machine rebooted) while the suite ran against it, and #{reason}.\n" <>
       Enum.join(lines, "\n") <>
       "\n\nWhat was tried: #{used(workload)} revision(s) to lower what the app uses under its own suite. " <>
       "The evidence says the machine may be too small for what the ticket's aim needs, or the aim needs more memory than the app can be given as built. " <>
       "A person decides: a larger machine for the app, a smaller aim, or a different approach, and approves the ticket again."}
  end

  defp note_unread(workload, lines, passes) do
    case Tickets.log_unread(workload, lines, passes, @read_passes) do
      :ok -> :ok
      {:error, message} -> Logger.error("could not say a log was unreadable: #{message}")
    end
  end

  defp unread_text(lines, passes) do
    "It was not revised: what #{if length(lines) == 1, do: "the check", else: "the checks"} printed could not be read in #{passes} passes, and a revision without it would be a guess.\n" <>
      Enum.map_join(lines, "\n", fn {name, why} -> "- #{name}: #{why}" end)
  end

  # What a failing check said, for the agent: the check's own title and summary and the
  # failing lines of its job's log, cut to what fits.
  @excerpt_bytes 8_000
  @separator "\n--- the end of the job's log ---\n"
  defp read_excerpt(workload, run) do
    summary =
      [run.title, run.summary]
      |> Enum.filter(&(is_binary(&1) and &1 != ""))
      |> Enum.join("\n")
      |> ControlPlane.Cut.first(1_500)

    case CodeHost.check_log(workload.repository, run.id) do
      {:ok, text} ->
        log =
          text
          |> strip_colours()
          |> LogExcerpt.cut(@excerpt_bytes - byte_size(summary) - byte_size(@separator))

        cond do
          log == "" ->
            {:unreadable, "the log was empty"}

          true ->
            %{runner: why, app: app} = AppMemory.read(text, run.name)
            {:ok, if(summary == "", do: log, else: summary <> @separator <> log), why, app}
        end

      {:error, message} ->
        {:unreadable, why_unreadable(message)}
    end
  end

  defp why_unreadable(message) do
    message = if is_binary(message), do: message, else: inspect(message)

    cause =
      cond do
        message =~ ~r/\b403\b|forbidden|not accessible/i ->
          "the token may not read job logs (permission)"

        message =~ ~r/\b410\b|\bgone\b|expired/i ->
          "the log has expired"

        message =~ ~r/\b404\b|not found/i ->
          "there is no log yet, or it is not for a finished job (not finished)"

        true ->
          "it could not be fetched"
      end

    "#{cause}: #{String.slice(message, 0, 200)}"
  end

  defp strip_colours(text), do: String.replace(text, ~r/\e\[[0-9;]*[A-Za-z]/, "")

  defp attempt(workload), do: WorkloadView.attempt(workload)

  # A check whose job reached its own time limit is a timeout, and not a failure of the change: the
  # run is slow or the machine it waits on is busy, so it is re-run once before a revision is
  # started, and a second timeout hands the ticket to a person instead of spending a revision on a
  # code change nobody has shown to be the cause. The code host reports a timeout in two ways, and
  # both are read:
  #
  #   * a check it cancelled, whose annotations say "The job has exceeded the maximum execution
  #     time";
  #   * a check it reports as failed, whose job ran at least `@timeout_floor_seconds` and whose
  #     log ends in the runner's own `##[error]The operation was canceled.` (the step was
  #     interrupted by the job's limit; a person's cancel is reported as cancelled). The limit
  #     itself is not readable, so the floor keeps a failure that merely says it was cancelled
  #     early, by a person or a runner that died, from being taken for one. A job with a limit
  #     shorter than the floor is revised as a failure, which is the conservative reading.
  #
  # Annotations or a log that cannot be read leave the check as the host reported it.
  @timeout_floor_seconds 10 * 60
  @log_tail_lines 5

  defp timed_out(workload, %Check{conclusion: "cancelled", id: id} = run, _rule?) do
    case CodeHost.check_annotations(workload.repository, id) do
      {:ok, annotations} ->
        if Enum.any?(annotations, &exceeded_time_limit?/1),
          do: %{run | conclusion: "timed_out"},
          else: run

      _ ->
        run
    end
  end

  defp timed_out(workload, %Check{conclusion: "failure", id: id} = run, true) do
    with true <- ran_long_enough?(run),
         {:ok, log} <- CodeHost.check_log(workload.repository, id),
         true <- ends_cancelled?(log) do
      %{run | conclusion: "timed_out"}
    else
      _ -> run
    end
  end

  defp timed_out(_workload, run, _rule?), do: run

  defp exceeded_time_limit?(message), do: message =~ ~r/exceeded the maximum execution time/i

  defp ran_long_enough?(%Check{started_at: %DateTime{} = from, completed_at: %DateTime{} = to}),
    do: DateTime.diff(to, from) >= @timeout_floor_seconds

  defp ran_long_enough?(_run), do: false

  # The runner's mark that a step was interrupted, among the last lines of the job's log.
  defp ends_cancelled?(log) do
    log
    |> strip_colours()
    |> String.split("\n", trim: true)
    |> Enum.map(&String.trim/1)
    |> Enum.reject(&(&1 == ""))
    |> Enum.take(-@log_tail_lines)
    |> Enum.any?(&(&1 =~ ~r/##\[error\]The operation was canceled\.?$/))
  end

  # The revisions used toward the budget: counted from the attempt the pull request had
  # reached when a maintainer last resumed it, so a resume grants a fresh budget.
  defp used(workload), do: attempt(workload) - workload.budget_base

  # The job that fails when any job it needs did not succeed.
  @aggregate "ci"

  defp judge(workload, required, runs, cancelled_suites, pull_and_number) do
    # Every check on the commit counts, not only the ones the ruleset requires: a
    # failing check is investigated whether or not it blocks a merge (ADR 0024). The
    # required ones must also have appeared.
    deferred = deferred(workload)

    # A person who has said the explanation for handing these over was wrong is not handed it again.
    timeout_rule? = reruns() > 0 and not HandOver.wrong?(workload)
    left_to = Enum.map(deferred, & &1.check)
    names = Enum.uniq(required ++ left_to ++ Map.keys(runs))
    looked_at = Enum.map(names, &{&1, runs[&1]})

    ended =
      for {name, run} <- looked_at,
          run != nil and run.state == :completed,
          do: {name, timed_out(workload, run, timeout_rule?)}

    # A run that is still going on the commit may be the one that superseded a cancelled
    # run of the same concurrency group, so while any is live a cancelled check is not a
    # result: it is waited on, not failed, revised or re-run. The cancelled run's aggregate
    # job does not end cancelled but failed, because it fails when a job it needs did not
    # succeed, so while a run is live a failed aggregate that belongs to a cancelled run
    # (the same check suite) waits as well, and the live run's own result is read once it
    # ends. Any other failure, including a failed aggregate of a run that was not cancelled,
    # is judged at once.
    live? = Enum.any?(looked_at, fn {_name, run} -> run != nil and run.state != :completed end)

    {superseded, ended} =
      if live? do
        Enum.split_with(ended, fn {name, run} ->
          run.conclusion == "cancelled" or
            (name == @aggregate and run.conclusion not in @good and
               MapSet.member?(cancelled_suites, run.suite))
        end)
      else
        {[], ended}
      end

    bad = for {name, run} <- ended, run.conclusion not in @good, do: {name, run}
    cancelled = for {name, run} <- bad, run.conclusion == "cancelled", do: {name, run}
    failed = Enum.map(bad, &elem(&1, 0))

    unfinished =
      for({name, run} <- looked_at, is_nil(run) or run.state != :completed, do: name) ++
        Enum.map(superseded, &elem(&1, 0))

    # With re-runs on, a check that timed out is re-run once and is no failure of the change;
    # with them off it is revised as any failure, as it always was.
    timeouts =
      if timeout_rule?,
        do: for({name, run} <- bad, run.conclusion == "timed_out", do: {name, run}),
        else: []

    real = (bad -- cancelled) -- timeouts

    revisable =
      workload
      |> revisable(pull_and_number)
      |> without_a_further_revision(workload, pull_and_number)

    # What a revision could not mend: the same checks are red at the base already.
    red_at_base =
      if real != [] and not HandOver.wrong?(workload),
        do: also_red_at_base(workload, real, pull_and_number),
        else: []

    # The checks a gate was left to that no run of has appeared for.
    absent = for check <- Enum.uniq(left_to), runs[check] == nil, do: check

    cond do
      failed != [] and real == [] and rerunnable?(workload, cancelled, timeouts) ->
        {:ok, {:rerun, for({name, run} <- cancelled ++ timeouts, do: {name, run.id})}}

      real == [] and Enum.any?(timeouts, fn {name, _} -> rerun_count(workload, name) >= 1 end) ->
        {:ok, timed_out_twice(Enum.sort(failed), Enum.map(timeouts, &elem(&1, 0)))}

      real != [] and length(red_at_base) == length(real) ->
        {:ok, red_at_base_too(Enum.sort(Enum.map(real, &elem(&1, 0))), pull_and_number)}

      real != [] and revisable == :yes ->
        {pull, number} = pull_and_number
        {:ok, {:revise, real, pull, number}}

      # Revisions are over, or none may be made, and the deployed app under test was already
      # revised for running out of memory: that ends blocked with the figures, not failed.
      real != [] and app_before(workload, real) != [] ->
        {:ok, app_memory_blocked(workload, app_before(workload, real), revisable)}

      failed != [] ->
        {:ok, failed(workload, Enum.sort(failed), real != [], revisable)}

      names == [] ->
        {:waiting, "no checks have been reported yet"}

      # Only a check a gate was left to is missing, and it has had long enough to
      # appear: nothing has run that gate, so the ticket does not wait for ever.
      absent != [] and Enum.sort(unfinished) == Enum.sort(absent) and past_grace?(workload) ->
        {:ok, {:failed, Enum.sort(absent), never_appeared(deferred, absent)}}

      unfinished != [] ->
        {:waiting, "still waiting for: #{Enum.join(Enum.sort(unfinished), ", ")}"}

      true ->
        {:ok, :done}
    end
  end

  # How long a check a gate was left to has to appear after the workload ended.
  @deferred_grace_seconds 20 * 60

  defp past_grace?(%{finished_at: %DateTime{} = finished}),
    do: DateTime.diff(DateTime.utc_now(), finished) >= @deferred_grace_seconds

  defp past_grace?(_workload), do: false

  defp never_appeared(deferred, absent) do
    lines =
      for %{gate: gate, check: check} <- deferred, check in absent do
        "- the gate `#{gate}` was left to the check `#{check}`"
      end

    "The workspace could not run these gates, and the checks they were left to never appeared on the pull request within #{div(@deferred_grace_seconds, 60)} minutes of the workload ending, so nothing has run them:\n" <>
      Enum.join(lines, "\n")
  end

  # The gates the workspace left to a check on the pull request: each gate, the
  # check, and why it was not run in the workspace.
  defp deferred(workload) do
    for %{"name" => gate, "result" => %{"outcome" => "deferred", "ci_check" => check} = result} <-
          WorkloadView.gates(workload),
        is_binary(check) and check != "",
        do: %{gate: gate, check: check, reason: result["reason"]}
  end

  # What was left to CI is said on the ticket when it is done, because the check it
  # was left to has been seen to pass. A pull request that was merged before it was
  # looked at has not been checked, so nothing is claimed for it.
  defp with_left_to_ci(workload, %{state: :open, merged: false}, verdict, notes) do
    case {done?(verdict), deferred(workload)} do
      {true, [_ | _] = left} ->
        lines =
          for %{gate: gate, check: check, reason: reason} <- left do
            "- `#{gate}`, left to the check `#{check}`, which passed: #{reason}"
          end

        text = "Left to CI (not run in the workspace):\n" <> Enum.join(lines, "\n")
        if notes, do: notes <> "\n\n" <> text, else: text

      _ ->
        notes
    end
  end

  defp with_left_to_ci(_workload, _pull, _verdict, notes), do: notes

  defp done?(:done), do: true
  defp done?({:done, _}), do: true
  defp done?(_), do: false

  # Every cancelled check has re-runs left, and every timed-out one has not been re-run yet: a
  # timeout is re-run once however many re-runs are allowed, since a second one is not luck.
  # With none allowed (the default) none has.
  defp rerunnable?(workload, cancelled, timeouts) do
    max = reruns()

    max > 0 and Enum.all?(cancelled, fn {name, _} -> rerun_count(workload, name) < max end) and
      Enum.all?(timeouts, fn {name, _} -> rerun_count(workload, name) < 1 end)
  end

  defp rerun_count(workload, name), do: Map.get(workload.reruns || %{}, name, 0)

  # The checks that ended at the job's time limit again after a re-run.
  defp timed_out_twice(names, timed_out) do
    {:blocked, names,
     "#{Enum.join(timed_out, ", ")} ended because the job reached its own time limit, and a re-run ended the same way. " <>
       "It was not revised: nothing shows that the change made it slow, and another revision would only spend the repository's CI minutes. " <>
       "A person decides: whether the time limit is too short, the job needs more than the machine it runs on, or it competes with other jobs for a shared resource, " <>
       "and runs it again once that is settled."}
  end

  # A check that fails on the base branch as well as on the pull request is red for a reason the
  # change did not bring, and a revision would be asked to fix what it did not break. Which of the
  # real failures are red on the base's newest run; a base that cannot be read says none.
  defp also_red_at_base(workload, real, {pull, _number}) do
    base = pull.base_ref || "main"

    case CodeHost.checks(workload.repository, base) do
      {:ok, runs} ->
        on_base = newest(runs)

        for {name, _run} = failing <- real, red_at?(on_base[name]), do: failing

      _ ->
        []
    end
  end

  defp red_at?(%Check{state: :completed, conclusion: conclusion}),
    do: conclusion in ["failure", "timed_out"]

  defp red_at?(_), do: false

  defp red_at_base_too(names, {pull, _number}) do
    base = pull.base_ref || "main"
    them = if length(names) == 1, do: "it", else: "them"

    {:blocked, names,
     "#{Enum.join(names, ", ")} also fail on `#{base}`, the base, so the base is already red for #{them} " <>
       "and a revision would be asked to mend what the change did not break. It was not revised. " <>
       "A person decides: mend the base first and run the checks again, or accept #{them} as known red and merge by hand."}
  end

  # A revision that pushed nothing left the head where it was, so another would start from the
  # same place and be told the same thing. A person who has re-approved the ticket since has asked
  # for a fresh try.
  defp without_a_further_revision(:yes, workload, {pull, _number}) do
    if pushed_nothing?(workload, pull),
      do: {:no, "the last revision pushed nothing, so another would start from the same head"},
      else: :yes
  end

  defp without_a_further_revision(other, _workload, _pull_and_number), do: other

  defp pushed_nothing?(
         %{
           workload: %{
             "revision" => %{"failures" => [_ | _]},
             "repository" => %{"baseCommit" => sha}
           }
         } = workload,
         pull
       )
       when is_binary(sha),
       do: sha == pull.head_sha and not resumed_since?(workload)

  defp pushed_nothing?(_workload, _pull), do: false

  # Whether a failing pull request is revised: revisions are on, there are some left,
  # and the pull request is a branch of this repository that the runtime made. Anything
  # else says why not.
  defp revisable(workload, {pull, _number}) do
    ref = pull.head_ref || ""

    cond do
      revisions() == 0 ->
        :off

      used(workload) >= revisions() ->
        :exhausted

      not Workloads.runtime_branch?(workload, ref) ->
        {:no, "its branch #{inspect(ref)} is not the one the runtime recorded for it"}

      pull.head_repository != workload.repository ->
        {:no, "its branch is in another repository"}

      # Closing a ticket says not to do it, so nothing more is spent on its pull request.
      Tickets.closed?(workload) ->
        {:no, "the ticket is closed"}

      true ->
        :yes
    end
  end

  # The verdict that ends in failure. When revisions were on and the failure was a
  # real one, it says why there was no revision, or what the revisions did.
  defp failed(_workload, names, false, _revisable), do: {:failed, names}
  defp failed(_workload, names, true, :off), do: {:failed, names}

  defp failed(_workload, names, true, {:no, reason}),
    do: {:failed, names, "It was not revised: #{reason}."}

  defp failed(workload, names, true, :exhausted) do
    lines =
      for {w, index} <- Enum.with_index(Workloads.chain(workload)), index > 0 do
        "- " <> revision_line(w.state, w.reason, index) <> "\n\n" <> Account.public_section(w)
      end

    {:failed, names,
     "Revisions made: #{used(workload)} of #{revisions()}.\n\n" <> Enum.join(lines, "\n\n")}
  end

  defp revisions,
    do: setting(:revisions)

  defp reruns, do: setting(:reruns)

  # A setting of settling, zero (none) unless set.
  defp setting(name), do: Config.get(:settle, name, 0)

  defp automerge?(repository), do: repository in Config.list(:settle, :automerge)
end
