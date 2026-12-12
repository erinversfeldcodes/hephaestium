defmodule ControlPlane.HandOver do
  @moduledoc """
  A pull request that settle hands to a person, because no revision could mend what is wrong
  with it, is a ticket that needs them. What was handed over is kept on the workload (the
  checks, and the text that says why), the person answers it on the dashboard, and the answer
  is kept beside it with who gave it and when:

    * `confirm`: the explanation is right. The ticket stays for the person to act on.
    * `wrong`, with a reason: the explanation is not right. The workload awaits settlement
      again, the checks are revised as any failing check is, and the reason is the first thing
      the run is told about them.

  Approving the ticket again resumes it, as it does any ticket whose pull request is open.
  """

  alias ControlPlane.Workload

  @answers ["confirm", "wrong"]

  @doc "The answers a person may give."
  @spec answers() :: [String.t()]
  def answers, do: @answers

  @doc """
  Whether the ticket's newest run of its own is settled with something handed over and the pull
  request is still open: the only time there is anything to answer. `pull` is the pull
  request as the control plane holds it, or nil when it holds none.
  """
  @spec open?(%{settled: boolean(), hand_over: map() | nil}, map() | nil) :: boolean()
  def open?(%{settled: true, hand_over: %{} = _handed}, pull),
    do: not match?(%{state: state} when state in ["merged", "closed"], pull)

  def open?(_run, _pull), do: false

  @doc "The ticket's newest workload of its own (never a review), or nil, from its workloads oldest first."
  @spec current([%Workload{}]) :: %Workload{} | nil
  def current(workloads),
    do: workloads |> Enum.reject(&is_map_key(&1.workload || %{}, "review")) |> List.last()

  @doc "What the person who answered a hand-over said, as a page reads it, or nil while nobody has."
  @spec answered(map()) :: map() | nil
  def answered(%{"answer" => answer} = handed) when answer in @answers,
    do: %{
      answer: answer,
      reason: handed["reason"],
      by: handed["by"],
      at: handed["at"]
    }

  def answered(_handed), do: nil

  @doc """
  Whether a person has said the explanation was wrong: settle then revises what it would have
  handed over, and does not hand it over again.
  """
  @spec wrong?(%Workload{}) :: boolean()
  def wrong?(%Workload{hand_over: %{"answer" => "wrong"}}), do: true
  def wrong?(_workload), do: false

  @doc "A failing check's text, with what the person said of it first when they said it was wrong."
  @spec instructed(%Workload{}, String.t()) :: String.t()
  def instructed(%Workload{hand_over: %{"answer" => "wrong"} = handed}, excerpt) do
    by = if is_binary(handed["by"]), do: " (#{handed["by"]})", else: ""

    "A person#{by} read why these checks were not revised and says it is wrong: " <>
      "#{handed["reason"]}\n\n" <> excerpt
  end

  def instructed(_workload, excerpt), do: excerpt
end
