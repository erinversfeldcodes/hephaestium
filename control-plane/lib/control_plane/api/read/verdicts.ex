defmodule ControlPlane.Api.Read.Verdicts do
  @moduledoc """
  What the reviews and the completeness judgements of a ticket said, and how much effort each lens
  went to.
  """

  import Ecto.Query

  alias ControlPlane.{Finding, Repo, Workload, WorkloadKind, Workloads}

  @doc """
  Every completeness verdict a ticket has had, oldest first. Each is the verdict as it passed
  the contract, with its requirements and the evidence for each, and when it was given. What
  an evaluation wrote is agent text, which is why this is read only behind the login.
  """
  @spec verdicts(String.t(), integer()) :: [map()]
  def verdicts(repository, number) do
    given =
      Repo.all(
        from w in Workload,
          where:
            w.repository == ^repository and w.ticket_number == ^number and w.state == "completed" and
              not is_nil(fragment("?->'completeness'", w.record)),
          order_by: [asc: w.inserted_at, asc: w.id],
          select: %{
            workload: w.id,
            at: coalesce(w.finished_at, w.inserted_at),
            verdict: fragment("?->'completeness'", w.record),
            trigger: fragment("?->'completeness'->'trigger'", w.workload)
          }
      )

    given
    |> Enum.zip([nil | given])
    |> Enum.map(fn {now, before} ->
      %{
        workload: now.workload,
        at: now.at,
        verdict: now.verdict,
        trigger: now.trigger || %{"kind" => "unknown"},
        changes: before && changes(before.verdict, now.verdict)
      }
    end)
  end

  # What changed in each requirement since the verdict before, matched by their text: met, not
  # met, new or gone.
  defp changes(before, now) do
    was = Map.new(List.wrap(before["requirements"]), &{&1["text"], &1["status"] == "met"})
    is = Map.new(List.wrap(now["requirements"]), &{&1["text"], &1["status"] == "met"})

    for {text, met} <- is do
      %{
        text: text,
        change:
          case Map.fetch(was, text) do
            :error -> "new"
            {:ok, false} -> if met, do: "newly_met", else: "unchanged_unmet"
            {:ok, true} -> if met, do: "unchanged_met", else: "newly_unmet"
          end
      }
    end ++ for({text, _} <- was, not Map.has_key?(is, text), do: %{text: text, change: "removed"})
  end

  @doc """
  How much reviewing a ticket needed: the rounds its runs read their own change in before
  pushing, the reviews and revisions after, and for each lens the findings it made. A finding
  is still there when the newest review under its lens, which is the one that read the latest
  commit, makes it again, and is resolved when an earlier review made it and that one does not.
  A finding is the same finding when its title and where it is are the same.

  Rounds are the reviews under a lens, counted from 1 in the order they were made. A finding
  carries the round that first raised it, every round that made it, the round that fixed it
  (the first review after its last appearance, or nil while it is still there), and the URL of
  the comment that review was posted as (nil when it was not posted). What the record does not
  have is nil.
  """
  @spec review_effort(String.t(), integer()) :: map()
  def review_effort(repository, number) do
    workloads =
      Workloads.for_ticket(repository, number,
        workload: ["review"],
        present: ["completeness", "gap", "revision"],
        record: ["steps", "review"]
      )

    steps =
      for %Workload{record: %{"steps" => steps}} <- workloads,
          step when is_map(step) <- steps,
          do: step

    reviewed =
      for %Workload{
            state: "completed",
            workload: %{"review" => %{"lens" => lens}},
            record: %{"review" => %{} = review}
          } = workload <- workloads,
          is_binary(lens),
          # A review that found nothing writes no findings at all; it is still a round.
          do:
            {lens,
             %{
               findings: for(%{} = f <- List.wrap(review["findings"]), do: f),
               url: workload.report_url
             }}

    lenses =
      reviewed
      |> Enum.group_by(&elem(&1, 0), &elem(&1, 1))
      |> Enum.map(fn {lens, rounds} -> lens_effort(lens, rounds) end)
      |> Enum.sort_by(& &1.lens)

    %{
      local_rounds:
        steps
        |> Enum.filter(&(&1["kind"] in ["STEP_KIND_REVIEW", "KIND_REVIEW"]))
        |> Enum.map(&(&1["round"] || 0))
        |> Enum.uniq()
        |> length(),
      reviews: Enum.count(workloads, &(WorkloadKind.of(&1.workload) == "review")),
      revisions: Enum.count(workloads, &(WorkloadKind.of(&1.workload) == "revision")),
      lenses: lenses
    }
  end

  defp lens_effort(lens, rounds) do
    key = fn finding -> {finding["title"], finding["location"]} end
    numbered = rounds |> Enum.with_index(1) |> Enum.map(fn {round, n} -> {n, round} end)
    last = length(rounds)

    found =
      numbered
      |> Enum.flat_map(fn {n, round} -> Enum.map(round.findings, &{n, round, &1}) end)
      |> Enum.group_by(fn {_, _, finding} -> key.(finding) end)
      |> Enum.map(fn {_key, [{raised, round, finding} | _] = seen} ->
        appeared = seen |> Enum.map(&elem(&1, 0)) |> Enum.uniq()
        latest = List.last(appeared)

        %{
          order: {raised, Enum.find_index(round.findings, &(key.(&1) == key.(finding)))},
          title: finding["title"],
          severity: finding["severity"],
          blocking: finding["blocking"] == true,
          state: if(latest == last, do: "remaining", else: "resolved"),
          location: Finding.place(finding["location"]),
          evidence: text(finding["evidence"]),
          revision: text(finding["revision"]),
          raised_round: raised,
          rounds: appeared,
          fixed_round: if(latest == last, do: nil, else: latest + 1),
          comment_url: round.url
        }
      end)
      |> Enum.sort_by(& &1.order)
      |> Enum.map(&Map.delete(&1, :order))

    %{
      lens: lens,
      reviews: length(rounds),
      found: length(found),
      resolved: Enum.count(found, &(&1.state == "resolved")),
      remaining: Enum.count(found, &(&1.state == "remaining")),
      findings: found
    }
  end

  defp text(value) when is_binary(value) and value != "", do: value

  defp text(_), do: nil
end
