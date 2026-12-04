defmodule ControlPlane.Findings do
  @moduledoc """
  Every finding the lenses made on a ticket, kept with whether it was right.

  Those read before the push are in the record of the run that read them, each with its lens,
  round and text and, once a later reading says, fixed or rejected. Those of the reviews on the
  pull request are in those reviews' records, and what became of one is what the next review
  under the same lens says: it is fixed when that review does not raise it again. A finding is
  the same finding when its lens, title and place are.

  A person may mark a finding wrong. That is theirs to say and is kept with their login, apart
  from the record, which says what happened and not whether it was right.
  """

  import Ecto.Query

  alias ControlPlane.{FindingMark, Repo, Workload, Workloads}

  @doc "A ticket's findings, oldest first, each as the API gives it."
  @spec of_ticket(String.t(), integer()) :: [map()]
  def of_ticket(repository, number) do
    workloads =
      Workloads.for_ticket(repository, number,
        workload: ["review"],
        record: ["prepushFindings", "review"]
      )

    found(workloads, marks(Enum.map(workloads, & &1.id)))
  end

  # The findings of one ticket's workloads, each with what a person said of it.
  defp found(workloads, marks) do
    (before_the_push(workloads) ++ in_review(workloads))
    |> Enum.map(fn finding ->
      Map.put(finding, :wrong, marks[{finding.workload, finding.key}])
    end)
  end

  defp before_the_push(workloads) do
    for %Workload{id: id, record: %{"prepushFindings" => [_ | _] = kept}} <- workloads,
        finding <- kept do
      entry(id, "before the push", finding["lens"], finding["round"] || 1, finding)
      |> Map.merge(%{
        outcome: outcome(finding["outcome"]),
        said_by: blank(finding["saidBy"])
      })
    end
  end

  defp in_review(workloads) do
    # A review that gave no verdict made no round: one that failed, was ended as not needed or
    # is still waiting has not read the change again, and so has not seen anything fixed.
    reviews =
      for %Workload{
            id: id,
            workload: %{"review" => %{"lens" => lens}},
            record: %{"review" => %{"findings" => findings}}
          } <- workloads,
          is_binary(lens),
          is_list(findings),
          do: {id, lens, findings}

    reviews
    |> Enum.group_by(&elem(&1, 1))
    |> Enum.flat_map(fn {_lens, rounds} -> lens_rounds(rounds) end)
    |> Enum.sort_by(& &1.order)
    |> Enum.map(&Map.delete(&1, :order))
  end

  defp lens_rounds(rounds) do
    numbered = Enum.with_index(rounds, 1)

    for {{id, lens, findings}, round} <- numbered, %{} = finding <- findings do
      later = Enum.find(numbered, fn {_, n} -> n == round + 1 end)

      outcome =
        case later do
          nil -> nil
          {{_, _, again}, _} -> if raised?(again, finding), do: "rejected", else: "fixed"
        end

      entry(id, "review", lens, round, finding)
      |> Map.merge(%{
        outcome: outcome,
        said_by: if(outcome, do: "the next review"),
        order: {Enum.find_index(numbered, &(elem(&1, 1) == round)), id}
      })
    end
  end

  defp raised?(findings, finding),
    do: Enum.any?(findings, &(&1["title"] == finding["title"] and place(&1) == place(finding)))

  defp entry(workload, source, lens, round, finding) do
    location = place(finding)

    %{
      workload: workload,
      key: key(lens, round, finding["title"], location),
      source: source,
      lens: lens,
      round: round,
      title: finding["title"],
      severity: finding["severity"],
      location: location,
      evidence: finding["evidence"],
      revision: finding["revision"]
    }
  end

  defp place(%{"location" => location}) when is_binary(location) and location != "", do: location

  defp place(%{"location" => %{"path" => path} = location}) when is_binary(path) do
    case location["line"] do
      line when is_number(line) -> "#{path}:#{trunc(line)}"
      _ -> path
    end
  end

  defp place(_), do: nil

  defp key(lens, round, title, location) do
    :crypto.hash(:sha256, Enum.join([lens, round, title, location], "|"))
    |> Base.encode16(case: :lower)
    |> binary_part(0, 16)
  end

  defp outcome("OUTCOME_FIXED"), do: "fixed"
  defp outcome("OUTCOME_REJECTED"), do: "rejected"
  defp outcome(_), do: nil

  defp blank(""), do: nil
  defp blank(text), do: text

  defp marks([]), do: %{}

  defp marks(ids) do
    Repo.all(
      from m in FindingMark,
        where: m.workload_id in ^ids,
        select: {m.workload_id, m.finding_key, m.marked_by, m.marked_at}
    )
    |> Map.new(fn {workload, key, by, at} -> {{workload, key}, %{by: by, at: at}} end)
  end

  @doc """
  A person's word on a finding: wrong, or taken back. `:ok` once it stands, `{:error, :unknown}`
  for a finding the workload does not have.
  """
  @spec mark(Ecto.UUID.t(), String.t(), boolean(), String.t()) :: :ok | {:error, :unknown}
  def mark(workload_id, key, wrong?, login) do
    case Workloads.get(workload_id) do
      %Workload{} = workload ->
        if Enum.any?(
             of_ticket(workload.repository, workload.ticket_number),
             &(&1.workload == workload.id and &1.key == key)
           ),
           do: write(workload.id, key, wrong?, login),
           else: {:error, :unknown}

      nil ->
        {:error, :unknown}
    end
  end

  defp write(id, key, true, login) do
    Repo.insert_all(
      FindingMark,
      [
        %{
          workload_id: id,
          finding_key: key,
          marked_by: login,
          marked_at: DateTime.utc_now()
        }
      ],
      on_conflict: :nothing
    )

    :ok
  end

  defp write(id, key, false, _login) do
    Repo.delete_all(from m in FindingMark, where: m.workload_id == ^id and m.finding_key == ^key)

    :ok
  end

  @doc """
  What each lens of a repository has made: how many findings, how many were fixed, how many
  raised again after the agent was sent to fix them, how many a person called wrong, and the
  share that were not wrong. A lens that raised none is not listed.
  """
  @spec precision(String.t()) :: %{String.t() => map()}
  def precision(repository) do
    repository
    |> all()
    |> Enum.group_by(& &1.lens)
    |> Map.new(fn {lens, findings} -> {lens, counts(findings)} end)
    |> Map.reject(fn {_lens, counts} -> counts.raised == 0 end)
  end

  @doc """
  Every finding the lenses made in a repository, each as `of_ticket/2` gives it, with the
  workload that holds it.
  """
  @spec all(String.t()) :: [map()]
  def all(repository) do
    workloads =
      Workloads.with_findings(repository,
        workload: ["review"],
        record: ["prepushFindings", "review"]
      )

    marks = marks(Enum.map(workloads, & &1.id))

    workloads
    |> Enum.group_by(& &1.ticket_number)
    |> Enum.flat_map(fn {ticket, of_the_ticket} ->
      for finding <- found(of_the_ticket, marks), do: Map.put(finding, :ticket, ticket)
    end)
  end

  defp counts(findings) do
    raised = length(findings)
    wrong = Enum.count(findings, & &1.wrong)

    %{
      raised: raised,
      fixed: Enum.count(findings, &(&1.outcome == "fixed")),
      rejected: Enum.count(findings, &(&1.outcome == "rejected")),
      wrong: wrong,
      precision: (raised - wrong) / raised
    }
  end
end
