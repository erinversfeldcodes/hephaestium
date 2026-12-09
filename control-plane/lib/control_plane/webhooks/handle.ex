defmodule ControlPlane.Webhooks.Handle do
  @moduledoc """
  What each event does. An event is a hint to look and never the thing looked at: it is
  matched against the database first, and only what belongs to a workload or a ticket the
  control plane has met can cause a read of the code host. The read then gives the current
  state, and the function called is the one the poll calls, so a late, repeated or
  out-of-order delivery changes nothing and a forged claim is no approval.

  The result is what the function called answered, or `{:error, message}` when the host could
  not be read and a later attempt may do better.
  """

  require Logger

  alias ControlPlane.{
    Evaluations,
    Gaps,
    Intake,
    Leases,
    PullRequests,
    ReadyRemovals,
    Settle,
    TraceEvents,
    Tracker,
    WaitingTickets,
    Workloads
  }

  alias ControlPlane.Webhooks.Event

  @spec run(Event.t()) :: term()
  def run(%Event{repository: repository} = event) do
    if repository in repositories() do
      result = handle(event)
      record_pull_request(event)
      note(event)
      result
    else
      :not_configured
    end
  end

  # What a change or its checks did moves the record of the pull request, which is read again
  # from the host so that the record is what the host says now. A host that cannot be read is
  # left to the hourly poll: the event's own work is not undone or retried for it.
  @pull_request_kinds [
    :checks_completed,
    :checks_changed,
    :change_updated,
    :change_merged,
    :change_closed
  ]

  defp record_pull_request(%Event{kind: kind} = event) when kind in @pull_request_kinds do
    results =
      if is_nil(event.number),
        do: PullRequests.refresh_head(event.repository, event.head),
        else: [PullRequests.refresh(event.repository, event.number)]

    for {:error, message} <- results do
      Logger.warning(
        "could not record a pull request of #{event.repository} after #{kind}: #{message}"
      )
    end

    :ok
  end

  defp record_pull_request(_event), do: :ok

  # What the event named, for the ticket's trace: the ticket's own events are the ticket's, and
  # what a change or its checks did is the pull request's. An event that names neither is not kept.
  defp note(%Event{kind: kind, number: number} = event) do
    subject =
      cond do
        kind in [:ticket_approved, :ticket_edited, :ticket_closed, :ticket_reopened] -> :ticket
        kind == :comment_added and event.on == :ticket -> :ticket
        true -> :pull_request
      end

    detail = %{"event" => Atom.to_string(kind)}

    detail =
      if event.cause, do: Map.put(detail, "cause", Atom.to_string(event.cause)), else: detail

    TraceEvents.note(event.repository, subject, number, "webhook", detail)
  end

  defp repositories, do: ControlPlane.Intake.repositories()

  # An approval is read from the ticket's history by intake, never from the event.
  defp handle(%Event{kind: :ticket_approved} = event),
    do: Intake.ticket(event.repository, event.number)

  # An edit, or the label coming off, matters to a ticket the control plane has met: one whose
  # workload may still be waiting. A running workload is untouched, as intake leaves it.
  defp handle(%Event{kind: :ticket_edited, cause: cause} = event) do
    own? = cause == :unapproved and ReadyRemovals.own?(event.repository, event.number)
    if cause == :unapproved and not own?, do: called_off(event.repository, event.number)

    result =
      if Workloads.for_ticket(event.repository, event.number, []) == [],
        do: :unknown_ticket,
        else: Intake.ticket(event.repository, event.number)

    # The note is spent when the delivery has been handled whole, so that one handled again
    # after a failure is still known for the control plane's own.
    if own? and not match?({:error, _}, result),
      do: ReadyRemovals.take?(event.repository, event.number)

    result
  end

  defp handle(%Event{kind: :ticket_closed} = event) do
    _ = Leases.cancel_queued(event.repository, event.number, "the ticket was closed")
    :ok = Workloads.settle_ticket(event.repository, event.number)
    :ok = Workloads.close_ticket(event.repository, event.number)
    :ok = WaitingTickets.clear(event.repository, event.number)

    if Evaluations.enabled?(event.repository) do
      case Tracker.parent(event.repository, event.number) do
        {:ok, nil} -> :no_parent
        {:ok, parent} -> Evaluations.roll_up_parent(event.repository, parent)
        {:error, message} -> {:error, message}
      end
    else
      :not_judged
    end
  end

  defp handle(%Event{kind: :ticket_reopened} = event) do
    :ok = Workloads.reopen_ticket(event.repository, event.number)
    Gaps.reopened(event.repository, event.number)
  end

  # A comment on a change is not a reply to a question.
  defp handle(%Event{kind: :comment_added, on: :change}), do: :not_a_ticket

  defp handle(%Event{kind: :comment_added} = event),
    do: Gaps.replies(event.repository, event.number)

  # Checks that have only changed settle nothing: they move the record of the pull request.
  defp handle(%Event{kind: :checks_changed}), do: :recorded

  defp handle(%Event{kind: :base_moved} = event), do: Settle.stale(event.repository)

  # Checks that name no change are matched by the commit they ran on, which the control plane
  # does not keep, so each workload awaiting settlement in the repository is looked at. That is
  # what the poll does, for the few that await.
  defp handle(%Event{kind: :checks_completed, number: nil} = event) do
    # Each is read in full when it is its turn to be settled, and not before.
    for slim <- Workloads.awaiting_settlement(event.repository, []),
        workload <- Workloads.in_full([slim]) do
      Settle.one(workload)
    end
  end

  defp handle(%Event{kind: kind, number: number})
       when kind in [:change_closed, :change_merged, :change_updated, :checks_completed] and
              is_nil(number),
       do: :no_change

  defp handle(%Event{kind: kind} = event)
       when kind in [:checks_completed, :change_closed, :change_merged, :change_updated] do
    for slim <- Workloads.for_change(event.repository, event.number, []) do
      change(kind, slim)
    end
  end

  # Awaiting settlement: whichever of these happened, the settling looks at the change. The
  # workload is read in full here, as it is settled, and not when the changes were listed.
  defp change(_kind, %{settled_at: nil} = slim), do: with_full(slim, &Settle.one/1)

  # Settled already: a merge is judged, and a head that moved is kept current. Anything else
  # is nothing to do, because a settled workload is not settled again, and nothing is read.
  defp change(:change_merged, slim), do: with_full(slim, &Evaluations.merged_workload/1)
  defp change(:change_updated, slim), do: with_full(slim, &Settle.keep_current/1)
  defp change(_kind, _slim), do: :settled

  # A workload that has gone since it was listed has nothing left to settle.
  defp with_full(slim, fun) do
    case Workloads.in_full([slim]) do
      [workload] -> fun.(workload)
      [] -> :gone
    end
  end

  # The ready label stands for a run that has not started, so a person taking it off calls that
  # run off. A revision, a review or a judgement was never waiting on the label. The control
  # plane's own removal calls nothing off.
  defp called_off(repository, number) do
    _ =
      Leases.cancel_queued(repository, number, "the ready label was removed", fn workload ->
        ControlPlane.WorkloadKind.of(workload.workload) == "implementation"
      end)

    :ok
  end
end
