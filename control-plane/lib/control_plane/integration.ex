defmodule ControlPlane.Integration do
  @moduledoc """
  How an epic is delivered (ADR 0051). By default each child ticket's pull request goes to the
  default branch. A repository can choose, with `HEPH_INTEGRATION`, that the children of an epic
  go to a branch of the epic's own, `epic/<number>`, and that one pull request then carries the
  whole epic to the default branch. An epic can choose either way for itself, with the label
  `heph:integration` or `heph:per-child`, whatever its repository chose.
  """

  alias ControlPlane.{CodeHost, Tracker}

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
