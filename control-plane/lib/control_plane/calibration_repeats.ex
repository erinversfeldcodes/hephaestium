defmodule ControlPlane.CalibrationRepeats do
  @moduledoc """
  Judging the same input again on purpose, so that a judge's flip rate is measured and does not
  wait for an input that happened to be judged twice.

  Off unless a person lists a repository (`HEPH_CALIBRATION_REPEATS`). For a listed repository a
  run of this module takes, among the lens readings and completeness evaluations that reached a
  verdict and that a person has labelled, the newest ones that have fewer than a stated number of
  repeats (`HEPH_CALIBRATION_REPEAT_EXTRA`, at most that many extra judgements of one input in
  all, however often this runs) and asks each again, for at most a stated number of such inputs
  (`HEPH_CALIBRATION_REPEAT_SUBJECTS`). Nothing is asked while an earlier repeat of the
  repository is still under way, so a slow queue is not piled onto.

  A repeat is a copy of the judged workload under an id of its own, so the judge is given the same
  input. It belongs to no ticket (its ticket number is 0, which no ticket has) and records, in its
  provenance, which workload it repeats. Nothing that settles a ticket or a pull request, counts
  the reviews of a pull request, offers something to label or comments is given it: its only
  readers are the flip rate and the spend ledger, where what it cost is the repository's judge
  spend, in the kind of step it was (a review or a completeness judgement).
  """

  import Ecto.Query
  import ControlPlane.WorkloadKind.Query

  alias ControlPlane.{Config, JudgeLabel, Repo, Runner, Workload, Workloads}

  @extra 1
  @subjects 5

  # How many of a repository's newest judged and labelled workloads are looked through.
  @looked_through 200

  @doc "How many extra judgements of one input are asked for at most, and how many inputs in a run."
  @spec limits() :: %{extra: pos_integer(), subjects: pos_integer()}
  def limits do
    %{
      extra: Config.get(:settle, :calibration_repeat_extra, @extra),
      subjects: Config.get(:settle, :calibration_repeat_subjects, @subjects)
    }
  end

  @doc "The repositories whose inputs are judged again on purpose."
  @spec repositories() :: [String.t()]
  def repositories, do: Config.list(:settle, :calibration_repeats)

  @doc "Ask the inputs of the named repositories again, within the bounds; what it asked for."
  @spec run() :: %{subjects: non_neg_integer(), created: non_neg_integer()}
  def run do
    %{extra: extra, subjects: most} = limits()

    Enum.reduce(repositories(), %{subjects: 0, created: 0}, fn repository, total ->
      left = most - total.subjects

      if left > 0 and not under_way?(repository) do
        asked = repository |> candidates(extra) |> Enum.take(left) |> Enum.map(&ask(&1, extra))

        %{
          subjects: total.subjects + Enum.count(asked, &(&1 > 0)),
          created: total.created + Enum.sum(asked)
        }
      else
        total
      end
    end)
  end

  defp under_way?(repository) do
    Repo.exists?(
      from w in Workload,
        where:
          w.repository == ^repository and repeat?(w.provenance) and
            w.state not in ^Workloads.terminal_states()
    )
  end

  # The newest labelled judgements that reached a verdict and have fewer than `extra` repeats,
  # each with how many it has.
  defp candidates(repository, extra) do
    repeats =
      from r in Workload,
        where: repeat?(r.provenance),
        group_by: fragment("?->>'calibrationRepeatOf'", r.provenance),
        select: %{of: fragment("?->>'calibrationRepeatOf'", r.provenance), n: count()}

    Repo.all(
      from w in Workload,
        as: :w,
        left_join: r in subquery(repeats),
        on: r.of == fragment("?::text", w.id),
        where:
          w.repository == ^repository and not repeat?(w.provenance) and w.state == "completed" and
            (fragment("?->'review'->>'verdict' IS NOT NULL", w.record) or
               fragment("?->'completeness'->>'verdict' IS NOT NULL", w.record)) and
            exists(from l in JudgeLabel, where: l.workload_id == parent_as(:w).id, select: 1) and
            coalesce(r.n, 0) < ^extra,
        order_by: [desc: w.inserted_at, desc: w.id],
        limit: ^@looked_through,
        select: {w, coalesce(r.n, 0)}
    )
  end

  # Ask one input again until it has `extra` repeats; how many were asked for.
  defp ask({%Workload{} = judged, have}, extra) do
    Enum.count(1..(extra - have)//1, fn _ -> match?({:ok, _}, repeat(judged)) end)
  end

  defp repeat(%Workload{} = judged) do
    Repo.transaction(fn ->
      with {:ok, copy} <-
             Workloads.create(Map.put(judged.workload, "id", Ecto.UUID.generate()),
               athenaeum_ref: get_in(judged.provenance || %{}, ["athenaeumRef"]),
               ticket_read_at: Workloads.ticket_read_at(judged),
               edit_told_at: Workloads.edit_told_at(judged)
             ),
           {1, _} <- belong_to_no_ticket(copy, judged),
           {:ok, _job} <- Runner.enqueue(copy.id) do
        copy
      else
        error -> Repo.rollback(error)
      end
    end)
  end

  defp belong_to_no_ticket(copy, judged) do
    Repo.update_all(
      from(w in Workload, where: w.id == ^copy.id),
      set: [
        ticket_number: 0,
        provenance: Map.put(copy.provenance || %{}, "calibrationRepeatOf", judged.id)
      ]
    )
  end
end
