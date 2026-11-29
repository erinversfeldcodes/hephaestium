defmodule ControlPlane.StandingFindings do
  @moduledoc """
  A blocking finding stands for a pull request until a commit that is not a merge of the base
  changes it. When the base is merged into a branch whose head was refused, the new head is
  the refused one with the base's changes beside it, and a fresh reading of it may simply not
  see what the first one saw: the lenses read each head alone, so a refusal vanished and the
  pull request was approved with the finding unfixed.

  `check/3` says, for the head about to be read, whether an earlier refused head of the same
  pull request stands: the head differs from it only by merges of the base, so its blocking
  findings are still the head's. A commit of the branch's own (a revision's, or a person's)
  anywhere between them makes the head a new one, read afresh as ever.

  It is one `compare` call for each earlier refused head, newest first, until one stands, and
  none for a pull request that was never refused.
  """

  alias ControlPlane.{CodeHost, Reviews, Workload}

  @doc """
  `{:stands, findings}` when the head differs from a refused earlier head only by merges,
  `:none` when it does not, and `{:error, message}` when it cannot be told, which is never
  an approval.
  """
  @spec check(%Workload{}, String.t(), String.t()) ::
          :none | {:stands, [map()]} | {:error, String.t()}
  def check(%Workload{} = workload, number, sha) do
    workload
    |> Reviews.refused_heads(number, sha)
    |> Enum.reduce_while(:none, fn {refused, findings}, :none ->
      case only_merges?(workload.repository, refused, sha) do
        true -> {:halt, {:stands, findings}}
        false -> {:cont, :none}
        {:error, message} -> {:halt, {:error, message}}
      end
    end)
  end

  # The head's first parents, followed back through the comparison, are every one of them a
  # merge (it has a second parent) until the refused head is reached. A head the comparison
  # does not list (it is not ahead of the refused one, or the comparison was cut short) cannot
  # be told; a first parent it does not list lies behind the refused head, so the branch was
  # rewritten and the head is a new one.
  defp only_merges?(repository, refused, sha) do
    case CodeHost.compare(repository, refused, sha) do
      {:ok, %{commits: commits}} ->
        parents = Map.new(commits, &{&1.sha, &1.parents})

        if Map.has_key?(parents, sha),
          do: walk(parents, sha, refused),
          else: {:error, cannot_tell(sha, refused, "it is not in the comparison")}

      {:error, message} ->
        {:error, cannot_tell(sha, refused, message)}
    end
  end

  defp walk(_parents, refused, refused), do: true

  defp walk(parents, sha, refused) do
    case parents do
      %{^sha => [first, _second | _]} -> walk(parents, first, refused)
      _ -> false
    end
  end

  defp cannot_tell(sha, refused, why),
    do: "could not tell whether #{sha} differs from #{refused} only by merges of the base: #{why}"
end
