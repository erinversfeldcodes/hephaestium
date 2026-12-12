defmodule ControlPlane.Replies do
  @moduledoc """
  A person answers the question a run ended blocked with. The answer is a comment on the ticket
  and the ready label applied again, both made with the person's own user token, so
  the label in the ticket's history names the person and intake reads them as the approver and
  checks, as it does for any approval, that they hold write access. Intake then
  starts the new run. The answer is also kept on the workload that asked, before anything is sent,
  and intake puts it in the request of every later workload on the ticket, which is how it reaches
  the agent: nothing here talks to a run.

  A ticket is answered only while its latest run is the one that asked, and only by a person who
  holds write access to the repository: that is checked before anything is sent, because a
  comment needs no such access on a public repository and would otherwise be made by someone
  whose approval would not count. The comment goes first, so a new run never starts without the
  answer.
  """

  require Logger

  alias ControlPlane.{
    Answers,
    CodeHost,
    HandOver,
    PullRequests,
    TicketLabels,
    Tickets,
    Tracker,
    Webhooks,
    Workload,
    Workloads
  }

  alias ControlPlane.Api.Read

  @max_length 8_000

  @doc "The longest reply, in characters."
  def max_length, do: @max_length

  @type failure ::
          :not_waiting
          | :cannot_write
          | :unsupported
          | :unavailable
          | {:comment | :approval, :unauthorized | :refused | :failed}

  @spec answer(String.t(), pos_integer(), String.t(), String.t(), String.t()) ::
          :ok | {:error, failure()}
  def answer(repository, number, login, token, body) do
    with {:ok, asked} <- waiting(repository, number),
         :ok <- supported(repository),
         :ok <- may_write(repository, login),
         :ok <- Answers.keep(asked.workload, body) do
      send_as(repository, number, token, body)
    end
  end

  @doc """
  A person answers what the ticket's pull request was handed over for (see
  `ControlPlane.HandOver`): `"confirm"` or `"wrong"`, with a reason. Only a person who holds
  write access may, and only while the ticket's newest run is settled with something handed over
  and its pull request is open. The answer is kept on the workload with who gave it and when;
  the ticket is told, as far as the tracker allows, and a ticket that was said to be wrong is
  settled again at once.
  """
  @spec answer_hand_over(String.t(), pos_integer(), String.t(), String.t(), String.t()) ::
          :ok | {:error, :not_handed_over | :cannot_write | :unavailable}
  def answer_hand_over(repository, number, login, answer, reason) do
    with {:ok, handed} <- handed_over(repository, number),
         :ok <- may_write(repository, login),
         :ok <-
           Workloads.answer_hand_over(handed.id, %{
             "answer" => answer,
             "reason" => if(reason == "", do: nil, else: reason),
             "by" => login,
             "at" => DateTime.utc_now() |> DateTime.truncate(:second) |> DateTime.to_iso8601()
           }) do
      told = Tickets.hand_over_answered(handed, answer, login, reason)

      with {:error, message} <- told,
           do: Logger.warning("could not say a hand-over was answered: #{message}")

      if answer == "wrong", do: Webhooks.wake_settling(handed)
      :ok
    end
  end

  defp handed_over(repository, number) do
    pull = PullRequests.for_tickets([{repository, number}])[{repository, number}]

    case HandOver.current(Workloads.for_ticket(repository, number)) do
      %Workload{} = workload ->
        run = %{settled: workload.settled_at != nil, hand_over: workload.hand_over}
        if HandOver.open?(run, pull), do: {:ok, workload}, else: {:error, :not_handed_over}

      nil ->
        {:error, :not_handed_over}
    end
  end

  defp waiting(repository, number) do
    case Enum.find(
           Read.Questions.questions(),
           &(&1.repository == repository and &1.ticket == number)
         ) do
      nil -> {:error, :not_waiting}
      asked -> {:ok, asked}
    end
  end

  defp supported(repository) do
    if :act_as_person in Tracker.capabilities(repository),
      do: :ok,
      else: {:error, :unsupported}
  end

  defp may_write(repository, login) do
    case CodeHost.permission(repository, login) do
      {:ok, permission} ->
        if CodeHost.writer?(permission), do: :ok, else: {:error, :cannot_write}

      {:error, _message} ->
        {:error, :unavailable}
    end
  end

  defp send_as(repository, number, token, body) do
    with :ok <- step(:comment, Tracker.comment_as(repository, number, token, body)) do
      step(:approval, Tracker.add_label_as(repository, number, token, TicketLabels.ready()))
    end
  end

  defp step(_name, :ok), do: :ok

  defp step(name, {:error, reason}) when reason in [:unauthorized, :refused],
    do: {:error, {name, reason}}

  defp step(name, {:error, _message}), do: {:error, {name, :failed}}
end
