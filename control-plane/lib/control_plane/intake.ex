defmodule ControlPlane.Intake do
  @moduledoc """
  Finding the tickets a maintainer has approved, and starting a workload for each.

  A ticket is approved by a label, `heph:ready`, applied by someone with write
  access to the repository (ADR 0020). The approval stands only while no one
  without write access has edited the ticket since it was given, because what the
  maintainer approved is the ticket as they read it. The ticket's workload is
  built by `heph workload`, with the maintainer who labelled it as the approver
  and the time they did it, so that the logic that builds a workload is the one
  `heph run` uses.

  Intake fails closed: anything GitHub or `heph` cannot say, or says an error
  about, is not an approval.
  """

  alias ControlPlane.{
    Aim,
    Answers,
    Backpressure,
    CodeHost,
    Diagnoses,
    EarlierAttempts,
    Evaluations,
    Integration,
    Prepush,
    Programs,
    Runner,
    Scheduling,
    Settle,
    TicketLabels,
    Tickets,
    Tracker,
    WaitingTickets,
    Webhooks,
    Workloads,
    WorkloadView,
    Config
  }

  require Logger

  @label TicketLabels.ready()
  @restart TicketLabels.restart()

  @type result :: :started | :resumed | {:evaluating, String.t()} | {:skipped, term()}

  @doc "Check every approved ticket of a repository, and start a workload for each that stands."
  @spec run(String.t()) :: [%{ticket: integer(), result: result()}] | {:error, String.t()}
  # While the database is struggling nothing is started: the ticket is still approved, and the
  # next pass takes it up.
  def run(repo) do
    if Backpressure.wait_seconds() > 0,
      do: [],
      else: Backpressure.watch(fn -> consider_all(repo) end)
  end

  defp consider_all(repo) do
    case Tracker.approved_tickets(repo, @label) do
      {:ok, approved} ->
        restarts = restarts_asked(repo)
        asked = MapSet.new(restarts, & &1.key)
        tickets = restarts ++ Enum.reject(approved, &(&1.key in asked))

        results =
          for ticket <- tickets do
            %{ticket: ticket.key, result: consider(repo, ticket)}
          end

        # A ticket that is no longer open and approved is not waiting any more.
        :ok = WaitingTickets.keep_only(repo, Enum.map(tickets, & &1.key))
        results

      {:error, message} ->
        {:error, message}
    end
  end

  # The tickets a person asked to have started again. A pass that cannot list them still
  # serves the approved ones; the label stays, so the next pass sees it.
  defp restarts_asked(repo) do
    case Tracker.approved_tickets(repo, @restart) do
      {:ok, tickets} ->
        tickets

      {:error, message} ->
        Logger.warning("could not list the tickets to start again in #{repo}: #{message}")
        []
    end
  end

  @doc """
  Check one approved ticket, and start a workload for it if the approval stands: what `run/1`
  does for each ticket of a repository, for the one a webhook named. The ticket's state is
  read here, never taken from the event, so a ticket closed since is left alone.
  """
  @spec ticket(String.t(), term()) :: result() | {:error, String.t()}
  def ticket(repo, key) do
    if Backpressure.wait_seconds() > 0,
      do: {:skipped, :database_struggling},
      else: Backpressure.watch(fn -> look_at(repo, key) end)
  end

  defp look_at(repo, key) do
    case Tracker.ticket(repo, key) do
      {:ok, %{state: :open} = ticket} ->
        consider(repo, ticket)

      {:ok, _closed} ->
        :ok = WaitingTickets.clear(repo, key)
        {:skipped, :ticket_closed}

      {:error, message} ->
        {:error, message}
    end
  end

  defp consider(repo, ticket) do
    if @restart in ticket.labels,
      do: consider_restart(repo, ticket),
      else: consider_approved(repo, ticket)
  end

  # A person asked for the ticket to start again: the same checks of who asked and what the
  # ticket said then, and no look at the earlier pull request, which is closed.
  defp consider_restart(repo, ticket) do
    number = ticket.key

    with {:ok, events} <- fetch(Tracker.ticket_history(repo, number, pages: :all)),
         {:ok, approval} <- approval(events, @restart),
         {:ok, true} <- writer(repo, approval.login, :approver_cannot_write),
         :ok <- not_started(repo, number, approval.at),
         :ok <- not_edited_since(repo, number, events, approval),
         :ok <- none_under_way(repo, number) do
      restart(repo, ticket, approval)
    else
      {:ok, false, reason} -> {:skipped, reason}
      {:skip, reason} -> {:skipped, reason}
      {:github_error, message} -> {:skipped, {:github_error, message}}
      other -> {:skipped, {:unexpected, inspect(other)}}
    end
  end

  defp none_under_way(repo, number) do
    if Enum.any?(
         Workloads.for_ticket(repo, number, []),
         &(&1.state in ControlPlane.WorkloadState.running())
       ),
       do: {:skip, :run_under_way},
       else: :ok
  end

  # The new run is made ready before the old pull request is closed, so that a ticket that
  # cannot be built keeps what it had. A pass that stops after closing closes nothing again:
  # it finds the pull request closed.
  defp restart(repo, ticket, approval) do
    number = ticket.key
    again = Workloads.restarts(repo, number) + 1

    with {:ok, workload} <- build(repo, number, approval),
         :ok <- note_blocks(repo, number, workload),
         :ok <- unblocked(workload),
         :ok <- aim_readable(workload),
         {:ok, workload} <- prepared(Map.put(workload, "restart", again), repo, number),
         :ok <- close_earlier(repo, number, approval.login),
         :ok <- Workloads.end_for_restart(repo, number),
         {:ok, record} <- create(workload),
         :ok <- WaitingTickets.clear(repo, number),
         {:ok, _job} <- Runner.enqueue(record.id) do
      _ = Tickets.restarted(record, ticket.labels)
      :started
    else
      other -> skipped(other)
    end
  end

  # What is added to a workload before it is made, whether the ticket is started or started again.
  defp prepared(workload, repo, number) do
    workload
    |> Answers.add(repo, number)
    |> EarlierAttempts.add(repo, number)
    |> Diagnoses.ask()
    |> judged_afterwards(repo)
    |> Prepush.add(repo)
  end

  # Why a ticket was not started, from what stopped it.
  defp skipped({:error, message}) when is_binary(message),
    do: {:skipped, {:could_not_build, message}}

  defp skipped({:blocked, numbers}), do: {:skipped, {:blocked_by, numbers}}
  defp skipped({:github_error, message}), do: {:skipped, {:github_error, message}}
  defp skipped({:could_not_build, message}), do: {:skipped, {:could_not_build, message}}
  defp skipped(other), do: {:skipped, {:unexpected, inspect(other)}}

  defp close_earlier(repo, number, login) do
    with %{} = workload <- Workloads.pull_request_workload(repo, number),
         {:ok, pull_number} <- Workloads.pull_request_number(workload),
         {:ok, %{state: :open}} <- fetch(CodeHost.change(repo, pull_number)),
         :ok <- said(repo, pull_number, login) do
      case CodeHost.close_change(repo, pull_number) do
        :ok -> :ok
        {:error, message} -> {:github_error, message}
      end
    else
      # No pull request to close, or one already merged or closed.
      nil -> :ok
      {:ok, _} -> :ok
      {:error, message} -> {:github_error, message}
      other -> other
    end
  end

  defp said(repo, number, login) do
    body =
      "**Hephaestium:** closed, because the ticket is started again from the current base, as #{login} asked. Its branch is left as it is."

    case CodeHost.comment_on_change(repo, number, body) do
      {:ok, _} -> :ok
      other -> other
    end
  end

  defp consider_approved(repo, ticket) do
    number = ticket.key

    with {:ok, events} <- fetch(Tracker.ticket_history(repo, number, pages: :all)),
         {:ok, approval} <- approval(events, @label),
         {:ok, true} <- writer(repo, approval.login, :approver_cannot_write),
         :ok <- not_started(repo, number, approval.at),
         :ok <- not_edited_since(repo, number, events, approval),
         {:ok, plan} <- plan(repo, number) do
      act(plan, repo, ticket, approval)
    else
      {:ok, false, reason} -> {:skipped, no_longer_waiting(repo, number, reason)}
      {:skip, reason} -> {:skipped, no_longer_waiting(repo, number, reason)}
      {:github_error, message} -> {:skipped, {:github_error, message}}
      {:could_not_build, message} -> {:skipped, {:could_not_build, message}}
      other -> {:skipped, {:unexpected, inspect(other)}}
    end
  end

  # An approval that does not stand, or a ticket already started, is not waiting for a workload.
  defp no_longer_waiting(repo, number, reason) do
    :ok = WaitingTickets.clear(repo, number)
    reason
  end

  # A new workload, unless the ticket's pull request is open: then that pull request is
  # resumed (#131). A ticket whose pull request is merged, closed, or not one the runtime
  # made is left to a person: a new run would collide with its branch.
  # A branch that was pushed and has no pull request comes first: opening it needs no agent.
  defp plan(repo, number) do
    case Workloads.unopened_pull_request(repo, number) do
      nil -> plan_for_pull_request(repo, number)
      %{state: "opening"} -> {:skip, :pull_request_being_opened}
      workload -> {:ok, {:open, workload}}
    end
  end

  defp plan_for_pull_request(repo, number) do
    case Workloads.pull_request_workload(repo, number) do
      nil ->
        {:ok, :build}

      workload ->
        with {:ok, pull_number} <- pull_request_number(workload),
             {:ok, pull} <- fetch(CodeHost.change(repo, pull_number)) do
          case resumable(repo, workload, pull) do
            :ok -> {:ok, {:resume, workload, pull}}
            :evaluate -> {:ok, {:evaluate, workload}}
            {:skip, _} = skip -> skip
          end
        end
    end
  end

  defp pull_request_number(workload) do
    case Workloads.pull_request_number(workload) do
      {:ok, number} -> {:ok, number}
      {:error, _} -> {:skip, :not_a_runtime_pull_request}
    end
  end

  # A pull request that merged leaves nothing to resume. For a repository that judges its
  # merged tickets, a re-approval asks for that judgement instead: whether the ticket the
  # pull request was for is finished, or what is still owed.
  defp resumable(repo, _workload, %{merged: true}),
    do: if(Evaluations.enabled?(repo), do: :evaluate, else: {:skip, :pull_request_merged})

  defp resumable(_repo, _workload, %{state: :closed}), do: {:skip, :pull_request_closed}

  defp resumable(repo, workload, %{state: :open} = change) do
    if Workloads.runtime_branch?(workload, change.head_ref) and change.head_repository == repo,
      do: :ok,
      else: {:skip, :not_a_runtime_pull_request}
  end

  defp resumable(_repo, _workload, _pull), do: {:skip, :not_a_runtime_pull_request}

  @doc false
  # A ticket once started again keeps saying so, so that a later run works on the same branch
  # and what it had before stays behind.
  def carrying_restart(workload, repo, number) do
    case Workloads.restarts(repo, number) do
      0 -> workload
      again -> Map.put(workload, "restart", again)
    end
  end

  defp act(:build, repo, ticket, approval) do
    number = ticket.key

    # The approval stands and there is no workload yet: the ticket waits until one is made.
    :ok = WaitingTickets.put(repo, number, approval.login, approval.at)

    with {:ok, workload} <- build(repo, number, approval),
         :ok <- WaitingTickets.put(repo, number, approval.login, approval.at, title(workload)),
         :ok <- note_blocks(repo, number, workload),
         :ok <- unblocked(workload),
         :ok <- aim_readable(workload),
         {:ok, workload} <- prepared(carrying_restart(workload, repo, number), repo, number),
         {:ok, record} <- create(workload),
         :ok <- Workloads.replace_queued(record),
         :ok <- WaitingTickets.clear(repo, number),
         {:ok, _job} <- Runner.enqueue(record.id) do
      :started
    else
      other -> skipped(other)
    end
  end

  # What was pushed is opened as it is, and the approval is spent on doing so. When the code
  # host still will not, the ticket is told once and each settle pass tries again.
  defp act({:open, workload}, repo, ticket, approval) do
    :ok = WaitingTickets.clear(repo, ticket.key)
    :ok = Workloads.await_opening(workload, approval.at)

    case Settle.open_pushed(Workloads.get(workload.id)) do
      :ok ->
        url = WorkloadView.pull_request_url(Workloads.get(workload.id))
        _ = Tickets.resumed(workload, ticket.labels, approval.login, url)

      {:error, message} ->
        _ = Tickets.not_opened(workload, ticket.labels, message)

      # A settle pass took it at this moment, and says what comes of it.
      :not_waiting ->
        :ok
    end

    :resumed
  end

  # The ticket is read again here, as it reads at this approval, so the revisions and reviews
  # that follow are not given the text stored at the first run. When it cannot be read nothing
  # is resumed: the approval stands and the next pass tries again.
  defp act({:resume, workload, change}, repo, ticket, approval) do
    case build(repo, ticket.key, approval) do
      {:ok, %{"ticket" => read} = built} when is_map(read) ->
        # What now blocks the ticket, so that its blocker is not held at the limit.
        :ok = note_blocks(repo, ticket.key, built)
        :ok = WaitingTickets.clear(repo, ticket.key)
        :ok = Workloads.resume(workload, approval.at, read)
        _ = Tickets.resumed(workload, ticket.labels, approval.login, change.url)
        # The resume is looked at now, and not at the next hour's pass.
        :ok = Webhooks.wake_settling(workload)
        :resumed

      {:could_not_build, message} ->
        {:skipped, {:could_not_build, "the ticket could not be read to resume it: #{message}"}}
    end
  end

  # The judgement is built for this approval, not the ticket's first one: a pass that sees an
  # approval looks for a workload that carries it, and without one asks again.
  defp act({:evaluate, workload}, repo, issue, approval) do
    :ok = WaitingTickets.clear(repo, issue.key)

    case Evaluations.after_merge(
           workload,
           %{login: approval.login, text: approval.text},
           :reapproved
         ) do
      {:started, id} -> {:evaluating, id}
      {:skipped, reason} -> {:skipped, reason}
    end
  end

  # A ticket that an open ticket blocks is not started: the work it waits for is not
  # there yet, and a run now would build on ground that is about to change. The ticket
  # stays approved, so it starts on a later pass once nothing open blocks it. The workload
  # carries the numbers as protobuf's JSON gives them, which is strings.
  # Kept whether or not the ticket is blocked: what a blocker unblocks makes it due sooner.
  defp note_blocks(repo, number, workload) do
    blockers = get_in(workload, ["ticket", "blockedBy"]) || []
    :ok = Scheduling.blocks(repo, number, Enum.map(blockers, &blocker_number/1))
    Scheduling.recalculate(repo)
  end

  defp unblocked(workload) do
    case get_in(workload, ["ticket", "blockedBy"]) do
      [_ | _] = blockers -> {:blocked, Enum.map(blockers, &blocker_number/1)}
      _ -> :ok
    end
  end

  # A ticket whose aim cannot be used is not started: what it wants measured would be judged
  # against nothing. It stays approved, so it starts once the aim is put right.
  defp aim_readable(workload) do
    case Aim.parse(get_in(workload, ["ticket", "body"])) do
      {:ok, _} -> :ok
      {:error, message} -> {:could_not_build, "the ticket's aim cannot be used: #{message}"}
    end
  end

  defp title(%{"ticket" => %{"title" => title}}) when is_binary(title), do: title
  defp title(_workload), do: nil

  defp blocker_number(number) when is_integer(number), do: number
  defp blocker_number(number) when is_binary(number), do: String.to_integer(number)

  defp fetch({:ok, value}), do: {:ok, value}
  defp fetch({:error, message}), do: {:github_error, message}

  # Who labelled the ticket and when: the most recent labelling counts.
  defp approval(events, label) do
    events
    |> Enum.filter(&(&1.kind == :labeled and &1.label == label))
    |> Enum.flat_map(fn event ->
      with login when is_binary(login) <- event.actor,
           %DateTime{} = at <- event.at do
        [%{login: login, at: at, text: event.at_text}]
      else
        _ -> []
      end
    end)
    |> case do
      [] -> {:skip, :no_approval_event}
      approvals -> {:ok, Enum.max_by(approvals, & &1.at, DateTime)}
    end
  end

  # Whether a login may write to the repository.
  defp writer(repo, login, reason) do
    case CodeHost.permission(repo, login) do
      {:ok, permission} ->
        if CodeHost.writer?(permission), do: {:ok, true}, else: {:ok, false, reason}

      {:error, message} ->
        {:github_error, message}
    end
  end

  defp resumed_for?(%{resumed_for: %DateTime{} = given}, at),
    do: DateTime.compare(given, at) == :eq

  defp resumed_for?(_workload, _at), do: false

  defp not_started(repo, number, at) do
    started? =
      repo
      |> Workloads.for_ticket(number, workload: ["approval"])
      |> Enum.any?(fn workload ->
        with text when is_binary(text) <- WorkloadView.approved_at(workload),
             {:ok, given, _} <- DateTime.from_iso8601(text) do
          DateTime.compare(given, at) == :eq
        else
          _ -> false
        end or resumed_for?(workload, at)
      end)

    if started?, do: {:skip, :already_started}, else: :ok
  end

  # An edit after the approval by someone who cannot write voids it: the maintainer
  # approved the ticket as they read it. An editor GitHub does not name cannot be
  # shown to be a maintainer.
  defp not_edited_since(repo, number, events, approval) do
    renamers =
      for event <- events,
          event.kind == :renamed,
          after?(event.at, approval.at),
          do: event.actor

    with {:ok, edits} <- fetch(Tracker.ticket_edits(repo, number)) do
      editors = for edit <- edits, after?(edit.at, approval.at), do: edit.editor

      editors_who_cannot_write(repo, Enum.uniq(renamers ++ editors))
    end
  end

  # :ok when every editor can write; the skip when one cannot, or is not named;
  # and an error when GitHub could not say whether one can.
  defp editors_who_cannot_write(repo, editors) do
    Enum.reduce_while(editors, :ok, fn
      nil, _ ->
        {:halt, {:skip, :edited_after_approval}}

      login, :ok ->
        case writer(repo, login, :edited_by_non_writer) do
          {:ok, true} -> {:cont, :ok}
          {:ok, false, _} -> {:halt, {:skip, :edited_after_approval}}
          {:github_error, message} -> {:halt, {:github_error, message}}
        end
    end)
  end

  # A time that was not given, or cannot be read, counts as after: it cannot be shown to be before.
  defp after?(%DateTime{} = time, at), do: DateTime.compare(time, at) == :gt
  defp after?(_, _), do: true

  @doc """
  Build the workload `heph` makes for a ticket and an approval, from the ticket as it reads
  now and the default branch's tip now. Another caller than intake needs one: judging a
  merged ticket starts from the ticket as it is, not as it was approved.
  """
  @spec build(String.t(), integer(), %{login: String.t(), text: String.t()}) ::
          {:ok, map()} | {:could_not_build, String.t()}
  def build(repo, number, approval) do
    arguments = [
      "workload",
      Integer.to_string(number),
      "--repo",
      repo,
      "--approver",
      approval.login,
      "--approved-at",
      approval.text,
      "--timeout-seconds",
      Integer.to_string(timeout_seconds())
    ]

    with true <- Programs.allowed?(heph()) || {:could_not_build, Programs.refusal(heph())},
         {:ok, environment} <- credential(repo),
         {:ok, base} <- base_branch(repo, number) do
      run_heph(arguments ++ base, number, approval, environment)
    end
  rescue
    error in ErlangError ->
      {:could_not_build, "heph could not be run: #{inspect(error.original)}"}
  end

  # A child of an epic that is delivered on an integration branch starts from that branch.
  defp base_branch(repo, number) do
    case Integration.base_for(repo, number) do
      {:ok, nil} -> {:ok, []}
      {:ok, branch} -> {:ok, ["--base-branch", branch]}
      {:error, message} -> {:could_not_build, message}
    end
  end

  # heph prints the workload on its standard output and may warn on its error output
  # while succeeding, so the two are kept apart; the error output is what a failure
  # says.
  # `heph` reads the ticket and the repository from the host, so it acts as the control plane does.
  defp credential(repo) do
    case CodeHost.environment(repo) do
      {:ok, environment} -> {:ok, environment}
      {:error, message} -> {:could_not_build, message}
    end
  end

  defp run_heph(arguments, number, approval, environment) do
    errors = Path.join(System.tmp_dir!(), "heph-errors-#{System.unique_integer([:positive])}")

    try do
      case System.cmd(
             "/bin/sh",
             [
               "-c",
               ~s(errors=$1; shift; exec "$@" 2>"$errors"),
               "sh",
               errors,
               heph() | arguments
             ],
             env: environment
           ) do
        {output, 0} ->
          check_built(output, number, approval)

        {output, _} ->
          {:could_not_build, String.trim(String.trim(output) <> " " <> String.trim(read(errors)))}
      end
    after
      File.rm(errors)
    end
  end

  defp read(path) do
    case File.read(path) do
      {:ok, text} -> text
      {:error, _} -> ""
    end
  end

  defp check_built(output, number, approval) do
    expected = Integer.to_string(number)

    with {:ok,
          %{"ticket" => %{"number" => ^expected}, "approval" => %{"approvedBy" => login}} =
            workload} <-
           Jason.decode(output),
         true <- login == approval.login do
      {:ok, workload}
    else
      _ -> {:could_not_build, "heph did not build a workload for ticket #{number}"}
    end
  end

  # Where the ticket is judged after its pull request merges, the pull request must only refer
  # to it: a merge that closes the ticket ends it before the judgement, which only judges open
  # tickets, so the agent's claim would stand in place of the evidence.
  defp judged_afterwards(workload, repo) do
    if Evaluations.enabled?(repo), do: Map.put(workload, "judgedAfterMerge", true), else: workload
  end

  defp create(workload) do
    case Workloads.create(workload) do
      {:ok, record} ->
        :ok = ControlPlane.ReadyRemovals.forget(record.repository, record.ticket_number)
        {:ok, record}

      {:error, reason} ->
        {:could_not_build, "the workload could not be kept: #{reason}"}
    end
  end

  @doc "The repositories the control plane watches; none named means every one it is told of."
  @spec repositories() :: [String.t()]
  def repositories, do: Config.list(:intake, :repositories)

  defp heph, do: Config.get(:intake, :heph, "heph")

  # How long a workload may run. An hour: from 2026-11-24 12:00 to 11-25 06:30 UTC completed
  # implementations took a median 20.4 minutes, and 20 runs were stopped at 30.1 minutes, most
  # while a full test suite was still running. `HEPH_WORKLOAD_TIMEOUT` changes it.
  @default_timeout_seconds 3600
  defp timeout_seconds do
    Config.get(:intake, :timeout_seconds, @default_timeout_seconds)
  end
end
