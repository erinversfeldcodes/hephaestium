defmodule ControlPlane.Api.Read.Questions do
  @moduledoc """
  The questions that runs stopped to ask, and what each is about and recommends.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, Text, Workload, WorkloadView}

  @doc """
  The questions waiting for a person: workloads that ended blocked with a question, for a ticket
  that has had no workload since (a later workload is what an answer starts).
  """
  @spec questions() :: [map()]
  def questions do
    waiting =
      Repo.all(
        from w in Workload,
          as: :asked,
          where: w.state == "blocked",
          where: fragment("coalesce(?->>'question', '') <> ''", w.record),
          where:
            not exists(
              from l in Workload,
                where:
                  l.repository == parent_as(:asked).repository and
                    l.ticket_number == parent_as(:asked).ticket_number and
                    l.inserted_at > parent_as(:asked).inserted_at,
                select: 1
            ),
          order_by: [desc: w.finished_at, desc: w.inserted_at, desc: w.id]
      )

    answers =
      ControlPlane.Answers.for_tickets(Enum.map(waiting, &{&1.repository, &1.ticket_number}))

    Enum.map(waiting, fn w ->
      asked = split_question(w.record["question"])

      %{
        workload: w.id,
        question: asked.question,
        about: asked.about,
        recommended: asked.recommended,
        repository: w.repository,
        ticket: w.ticket_number,
        title: WorkloadView.ticket_title(w),
        asked_at: w.finished_at,
        earlier_answer:
          ControlPlane.Answers.earlier(
            Map.get(answers, {w.repository, w.ticket_number}, []),
            w.record["question"]
          )
      }
    end)
  end

  # What an agent wrote as its question: the question, then optionally the requirement it is about
  # (a line `About:`) and the answer it would choose (a line `Recommended answer:`, which runs to
  # the end). A question that has neither is served as written.
  defp split_question(text) when is_binary(text) do
    lines = String.split(text, "\n")

    {before, recommended} =
      case Enum.split_while(lines, &(not String.starts_with?(&1, "Recommended answer:"))) do
        {before, [first | rest]} ->
          answer = String.trim_leading(String.replace_prefix(first, "Recommended answer:", ""))
          {before, String.trim(Enum.join([answer | rest], "\n"))}

        {before, []} ->
          {before, nil}
      end

    {about, question} = Enum.split_with(before, &String.starts_with?(&1, "About:"))

    %{
      question: question |> Enum.join("\n") |> String.trim(),
      about:
        case about do
          [line | _] ->
            line |> String.replace_prefix("About:", "") |> String.trim() |> Text.blank()

          [] ->
            nil
        end,
      recommended: if(recommended in [nil, ""], do: nil, else: recommended)
    }
  end

  defp split_question(other), do: %{question: other, about: nil, recommended: nil}
end
