defmodule ControlPlane.Integration do
  @moduledoc """
  How an epic is delivered. By default each child ticket's pull request goes to the
  default branch. A repository can choose, with `HEPH_INTEGRATION`, that the children of an epic
  go to a branch of the epic's own, `epic/<number>`, and that one pull request then carries the
  whole epic to the default branch. An epic can choose either way for itself, with the label
  `heph:integration` or `heph:per-child`, whatever its repository chose. An epic with both labels
  is delivered per child: the choice to keep to the default behaviour wins, since it is the one
  that cannot strand work on a branch nobody merges.

  An epic has one delivery, ever: the database refuses a second, so two passes that both find
  nothing delivered make one workload and the other is told it was already made. A delivery whose
  pull request is refused stays waiting, and the alert `pull_request_not_opened` says so.
  """

  alias ControlPlane.{CodeHost, PullRequests, Tracker, Workload, Workloads}

  @on "heph:integration"
  @off "heph:per-child"

  @doc "Whether the repository chose to deliver its epics on an integration branch."
  @spec enabled?(String.t()) :: boolean()
  def enabled?(repository), do: repository in (settings()[:integration] || [])

  @doc "The name of an epic's integration branch."
  @spec branch(integer() | String.t()) :: String.t()
  def branch(epic), do: "epic/#{epic}"

  @doc """
  Whether an epic is delivered on its integration branch: its own label says, and where it says
  nothing its repository's choice does.
  """
  @spec integrated?(String.t(), [String.t()]) :: boolean()
  def integrated?(repository, labels) do
    cond do
      @off in labels -> false
      @on in labels -> true
      true -> enabled?(repository)
    end
  end

  @doc """
  The branch a ticket's change is to be based on and delivered to: nil for the default branch (the
  ticket is no epic's child, or its epic is delivered per child), or the epic's integration
  branch, made from the default branch's tip when it is not yet there.
  """
  @spec base_for(String.t(), integer()) :: {:ok, String.t() | nil} | {:error, String.t()}
  def base_for(repository, number) do
    with {:ok, parent} <- Tracker.parent(repository, number) do
      case parent do
        %{key: epic, labels: labels} ->
          if integrated?(repository, labels), do: ensure(repository, epic), else: {:ok, nil}

        _ ->
          {:ok, nil}
      end
    end
  end

  @doc """
  Where an integrated epic is in its delivery, once its children have all closed: `:assemble` when
  no pull request has been made for its branch, `:wait` while the one that was is open, `:judge`
  when it has merged (only then is what the children built where the judgement looks), and
  `:stopped` when it was closed without merging, which a person decided and nothing redoes.
  """
  @spec stage(String.t(), integer()) :: :assemble | :wait | :judge | :stopped
  def stage(repository, epic) do
    # The database allows one delivery for an epic, so there is no later one to look for.
    case repository |> Workloads.for_ticket(epic, []) |> Enum.find(&assembly?/1) do
      nil ->
        :assemble

      delivery ->
        cond do
          is_nil(delivery.settled_at) -> :wait
          merged?(repository, epic) -> :judge
          true -> :stopped
        end
    end
  end

  defp assembly?(%Workload{assembly_branch: branch}), do: is_binary(branch)

  defp merged?(repository, epic),
    do:
      match?(
        %{state: "merged"},
        PullRequests.for_tickets([{repository, epic}])[{repository, epic}]
      )

  @doc """
  Make the delivery of an epic whose children have all closed: a workload that ends with the
  epic's branch pushed, so that the pull request is opened, checked, reviewed and merged by what
  does that for every other. It is approved as the work beneath it was.
  """
  @spec assemble(String.t(), integer(), [map()], map()) ::
          {:assembled, Ecto.UUID.t()} | {:skipped, term()}
  def assemble(repository, epic, children, approval) do
    with {:ok, built} <- ControlPlane.Intake.build(repository, epic, approval),
         title = "Epic ##{epic}: #{get_in(built, ["ticket", "title"])}",
         {:ok, record} <-
           Workloads.create_assembly(
             built,
             branch(epic),
             title,
             body(repository, epic, children)
           ) do
      {:assembled, record.id}
    else
      {:could_not_build, message} -> {:skipped, {:could_not_build, message}}
      {:error, :already_assembled} -> {:skipped, :already_assembled}
      other -> {:skipped, {:unexpected, inspect(other)}}
    end
  end

  # The pull request refers to the epic where the epic is to be judged after it merges, because a
  # merge that closes the ticket would end it before the judgement, which only judges open ones.
  defp body(repository, epic, children) do
    refers = if ControlPlane.Evaluations.enabled?(repository), do: "Refs", else: "Closes"
    listed = Enum.map_join(children, "\n", &"- ##{&1.key}")

    "Carries the work of epic ##{epic} from #{branch(epic)} to the default branch. " <>
      "Its children, each merged on that branch:\n\n#{listed}\n\n#{refers} ##{epic}"
  end

  defp ensure(repository, epic) do
    name = branch(epic)

    case CodeHost.ensure_branch(repository, name) do
      {:ok, _} ->
        {:ok, name}

      {:error, message} ->
        {:error, "the integration branch #{name} could not be made: #{message}"}
    end
  end

  defp settings, do: Application.get_env(:control_plane, :settle) || []
end
