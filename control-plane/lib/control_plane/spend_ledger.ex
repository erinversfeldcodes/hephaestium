defmodule ControlPlane.SpendLedger do
  @moduledoc """
  The spend ledger as it is read by approver: every row with an approver or an explicit nil.

  A row written since the approver was kept carries it. A row written before has none, and is
  given the approver of its workload by a join at read time, so no row is changed and the
  ledger stays append-only. A row whose workload has since been removed has nobody: if
  workloads are ever pruned, their rows show as unattributed. A reader of spend by approver
  reads through here and never applies the rule itself.
  """

  import Ecto.Query

  alias ControlPlane.{Repo, SpendEntry}

  @doc """
  A query over the ledger's rows, each with its approver (the `approver` field) resolved. Narrow
  it as any query over `SpendEntry`.
  """
  @spec entries() :: Ecto.Queryable.t()
  def entries, do: from(e in {"spend_ledger", SpendEntry})

  @doc """
  What each approver spent, as a map from a unit to a map from an approver to an amount, where
  the key `nil` is what nobody is known to have approved. Each unit is on its own and never
  added to another, and the amounts of one unit add up to the ledger's total in it.
  """
  @spec totals_by_approver(Ecto.Queryable.t()) :: %{
          String.t() => %{(String.t() | nil) => float()}
        }
  def totals_by_approver(query \\ entries()) do
    Repo.all(
      from e in query,
        group_by: [e.unit, e.approver],
        select: {e.unit, e.approver, sum(e.amount)}
    )
    |> Enum.group_by(&elem(&1, 0), &{elem(&1, 1), elem(&1, 2)})
    |> Map.new(fn {unit, pairs} -> {unit, Map.new(pairs)} end)
  end
end
