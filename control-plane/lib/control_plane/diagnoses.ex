defmodule ControlPlane.Diagnoses do
  @moduledoc """
  What stopped failed runs, as each run's own diagnosis said it. A run is asked for one when it
  is made, and told the causes recently seen so that the same cause is named the same way. A
  cause in the system that runs the work, which stops several tickets, is proposed once as a
  ticket against that system, which a person approves or does not.

  A diagnosis is a model's reading of a summary: a finding, never an instruction.
  """

  import Ecto.Query

  require Logger

  alias ControlPlane.{Account, Dashboard, Repo, Tracker, Workload}

  # Three different tickets stopped by one cause in a week: one ticket failing again and again
  # is that ticket's trouble, and two can be chance. Not measured: production had diagnosed no
  # run when this was set (2026-12-01). Too low costs a proposal a person closes; too high
  # leaves a repeated cause unraised.
  @tickets 3
  @days 7
  # Enough names for the causes of a bad week, and few enough to read at a glance.
  @known 20

  @doc "Ask a run being made for a diagnosis of its failure, if diagnoses are on."
  @spec ask(map()) :: map()
  def ask(workload) do
    # A request made from an earlier run's carries what that one asked.
    workload = Map.drop(workload, ["diagnose", "knownCauses"])

    if Application.get_env(:control_plane, :diagnose, true) do
      workload = Map.put(workload, "diagnose", true)

      case known_causes() do
        [] -> workload
        causes -> Map.put(workload, "knownCauses", causes)
      end
    else
      workload
    end
  end

  defp since, do: DateTime.add(DateTime.utc_now(), -@days * 86_400, :second)

  # The causes in the system seen lately, the most recently seen first.
  defp known_causes, do: known_causes_query() |> Repo.all() |> Enum.filter(&cause?/1)

  @doc false
  def known_causes_query do
    since = since()

    from w in Workload,
      where:
        w.inserted_at > ^since and
          fragment("?->'diagnosis'->>'harness' = 'true'", w.record) and
          fragment("coalesce(?->'diagnosis'->>'cause', '') <> ''", w.record),
      group_by: fragment("1"),
      order_by: [desc: max(w.inserted_at)],
      limit: @known,
      select: fragment("?->'diagnosis'->>'cause'", w.record)
  end

  # A cause is a model's word and goes into a title and a key, so only a short name is one:
  # the shape and length the executor holds it to.
  defp cause?(cause),
    do: is_binary(cause) and byte_size(cause) <= 60 and cause =~ ~r/\A[a-z0-9]+(-[a-z0-9]+)*\z/

  @doc "What stopped the run, for a person. Nil when it has no diagnosis."
  @spec said(%Workload{}) :: String.t() | nil
  def said(%Workload{record: %{"diagnosis" => %{"said" => said}}})
      when is_binary(said) and said != "",
      do: said

  def said(_workload), do: nil

  @doc """
  Propose a ticket for the cause that stopped this run, when it is a cause in the system and
  it has now stopped enough different tickets. Once for each cause: a proposal that could not
  be made is tried again at the next run that has the cause.
  """
  @spec raise_repeated(%Workload{}) :: :ok
  def raise_repeated(
        %Workload{record: %{"diagnosis" => %{"harness" => true, "cause" => cause}}} = workload
      )
      when is_binary(cause) do
    with true <- cause?(cause),
         stopped = stopped_by(cause),
         true <- length(stopped) >= @tickets do
      propose(workload, cause, stopped)
    end

    :ok
  end

  def raise_repeated(_workload), do: :ok

  # The tickets the cause stopped in the window, each once, with its newest run.
  defp stopped_by(cause), do: cause |> stopped_by_query() |> Repo.all()

  # Of each run only what the proposal says of it is read: not its request, and of its record
  # the diagnosis alone.
  @doc false
  def stopped_by_query(cause) do
    since = since()

    from w in Workload,
      where:
        w.inserted_at > ^since and
          fragment("?->'diagnosis'->>'harness' = 'true'", w.record) and
          fragment("?->'diagnosis'->>'cause' = ?", w.record, ^cause),
      distinct: [w.repository, w.ticket_number],
      order_by: [w.repository, w.ticket_number, desc: w.inserted_at],
      select: %Workload{
        id: w.id,
        repository: w.repository,
        ticket_number: w.ticket_number,
        record: fragment("jsonb_build_object('diagnosis', ?->'diagnosis')", w.record)
      }
  end

  defp propose(workload, cause, stopped) do
    repository = Application.get_env(:control_plane, :harness_repository) || workload.repository

    # Claimed before the call, so that two runs ending at once do not both make one.
    {claimed, _} =
      Repo.insert_all(
        "raised_causes",
        [%{cause: cause, repository: repository, raised_at: DateTime.utc_now()}],
        on_conflict: :nothing,
        conflict_target: [:cause]
      )

    if claimed == 1 do
      title = "Runs keep stopping for one cause: #{cause}"

      case create(repository, title, stopped) do
        {:ok, ticket} ->
          Repo.update_all(from(r in "raised_causes", where: r.cause == ^cause),
            set: [ticket_number: ticket.key]
          )

        {:error, message} ->
          Repo.delete_all(from(r in "raised_causes", where: r.cause == ^cause))
          Logger.warning("could not propose a ticket for the cause #{cause}: #{message}")
      end
    end
  end

  # A raise is an answer too: a claim left behind would stop the cause ever being raised.
  defp create(repository, title, stopped) do
    Tracker.create_ticket(repository, title, body(repository, stopped))
  rescue
    exception -> {:error, Exception.message(exception)}
  end

  # The proposal may be filed where more people can read than where the runs were, so of
  # another repository it says only how many tickets, and nothing of what they are.
  defp body(repository, stopped) do
    {here, elsewhere} = Enum.split_with(stopped, &(&1.repository == repository))
    lines = Enum.map(here, &"- ##{&1.ticket_number}: #{account(&1)}")

    lines =
      case length(elsewhere) do
        0 -> lines
        count -> lines ++ ["- #{count} tickets in other repositories, which are not named here"]
      end

    """
    Hephaestium diagnosed the same cause, in the system that runs the work, on #{length(stopped)} tickets in the last #{@days} days. Each diagnosis is a model's reading of a run, to check and not to take as fact.

    #{Enum.join(lines, "\n")}

    This ticket is a proposal. Nothing runs it until a person approves it.
    """
  end

  # What the agent wrote is read behind the login where there is one to point to.
  defp account(run) do
    case Dashboard.run_link(run) do
      nil -> run |> said() |> to_string() |> Account.clean() |> String.slice(0, 300)
      link -> "the diagnosis is read on the dashboard: #{link}"
    end
  end
end
