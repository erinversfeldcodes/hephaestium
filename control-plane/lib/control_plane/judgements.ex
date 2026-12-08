defmodule ControlPlane.Judgements do
  @moduledoc """
  What a model judge says of a run, kept in the run's record and offered to a person to label: a
  skill that was followed, a call that served the ticket. Each kind of judgement is a module that
  says what it is called, which setting names the repositories it is asked of, and where the
  record keeps what the judge said; this module asks for the judgement of a run being made and
  lists the judgements a person can check, for every kind alike.

  A judgement is a model's reading of a summary of the run, a finding and never a fact. A run is
  asked for one only where a person named its repository; with nothing named none is asked for
  and none is paid for.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, Workload, WorkloadKind}

  # The kinds of run that change code, which a judge is asked about.
  @changes ["implementation", "revision"]

  @looked_through 300

  @doc "The judge's name in the calibration."
  @callback judge() :: String.t()

  @doc "The setting (of the settle configuration) that names the repositories this is asked of."
  @callback setting() :: atom()

  @doc "The member of the request that tells the executor to have the run judged."
  @callback flag() :: String.t()

  @doc "The member of the run's record that holds what the judge said."
  @callback field() :: String.t()

  @doc "What the judge said, in the shape the API serves it."
  @callback of_record(map() | nil) :: term()

  @doc """
  What a person is shown to label one thing the judge said of a run, or nothing where it says
  nothing to check: the `kind`, `id`, `judge_call` and `shown` of the labelling queue's entry.
  """
  @callback subject(run_id :: Ecto.UUID.t(), judgement :: map()) :: map() | nil

  @doc "Ask a run being made to be judged, when its repository is named and the run changes code."
  @spec ask(module(), map(), String.t()) :: map()
  def ask(judgement, workload, repository) do
    named = (Application.get_env(:control_plane, :settle) || [])[judgement.setting()] || []

    if repository in named and WorkloadKind.of(workload) in @changes,
      do: Map.put(workload, judgement.flag(), true),
      else: Map.delete(workload, judgement.flag())
  end

  @doc """
  The judgements of a repository's newest runs that a person can check, as the labelling queue
  offers them. `under` is what each run was made under, by workload.
  """
  @spec subjects(module(), String.t(), map()) :: [map()]
  def subjects(judgement, repository, under) do
    field = judgement.field()

    Repo.all(
      from w in Workload,
        where:
          w.repository == ^repository and
            fragment("?->(?::text) IS NOT NULL", w.record, ^field) and
            fragment("jsonb_array_length(?->(?::text)) > 0", w.record, ^field),
        order_by: [desc: w.inserted_at],
        limit: @looked_through,
        select: %{
          id: w.id,
          ticket: w.ticket_number,
          judgements: fragment("?->(?::text)", w.record, ^field)
        }
    )
    |> Enum.flat_map(fn run ->
      made = under[run.id] || %{model: nil, version: nil}

      for judged <- run.judgements,
          %{} = subject <- [judgement.subject(run.id, judged)] do
        Map.merge(subject, %{
          workload: run.id,
          repository: repository,
          ticket: run.ticket,
          judge: judgement.judge(),
          model: made.model,
          version: made.version
        })
      end
    end)
  end

  @doc "The text the judge gave, or nothing where it gave none."
  @spec blank(String.t() | nil) :: String.t() | nil
  def blank(""), do: nil
  def blank(text), do: text
end
