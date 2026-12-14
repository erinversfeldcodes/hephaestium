defmodule ControlPlane.SpendApprover do
  @moduledoc """
  What an approver has spent, and what every approver has: the roll-ups of `ControlPlane.Spend`
  by who approved the work. Attribution is by workload, so a ticket two people approved is
  split between them by the workload each approved. Each unit is on its own and never added to
  another, and what nobody is known to have approved is a row of its own with an approver of
  `nil`, never left out, so that the approvers and the unattributed add up to the ledger.

  Every row is read through `ControlPlane.SpendLedger`, which resolves the approver of a row
  written before it was kept, and this module never applies that rule itself.
  """

  import Ecto.Query

  alias ControlPlane.{Clock, Repo, SpendLedger}

  @doc """
  What the work a login approved has spent in a repository: its totals, what each kind of step
  spent, and how many workloads spent it. The login is matched without regard to case, as logins
  are kept in lower case.
  """
  @spec approver(String.t(), String.t()) :: %{
          totals: map(),
          by_kind: %{String.t() => map()},
          workloads: non_neg_integer()
        }
  def approver(repository, login) do
    login = String.downcase(login)

    rows =
      Repo.all(
        from e in SpendLedger.entries(),
          where: e.repository == ^repository and e.approver == ^login
      )

    %{
      totals: totals(rows),
      by_kind:
        rows |> Enum.group_by(& &1.kind) |> Map.new(fn {kind, rows} -> {kind, totals(rows)} end),
      workloads: workloads(rows)
    }
  end

  @doc """
  What each approver spent in a repository over the last `days`, the one who spent most first
  (dollars, then tokens, then the login), with the unattributed, whose approver is `nil`, where
  there is any. Each is `%{approver: login | nil, totals: map, workloads: n}`.
  """
  @spec by_approver(String.t(), pos_integer(), DateTime.t()) :: [map()]
  def by_approver(repository, days, now \\ DateTime.utc_now()) do
    since = Clock.days_ago(now, days)

    Repo.all(
      from e in SpendLedger.entries(),
        where: e.repository == ^repository and e.occurred_at >= ^since
    )
    |> Enum.group_by(& &1.approver)
    |> Enum.map(fn {approver, rows} ->
      %{approver: approver, totals: totals(rows), workloads: workloads(rows)}
    end)
    |> Enum.sort_by(
      &{-Map.get(&1.totals, "usd", 0.0), -Map.get(&1.totals, "tokens", 0.0), &1.approver || ""}
    )
  end

  # Each unit on its own.
  defp totals(rows) do
    rows
    |> Enum.group_by(& &1.unit, & &1.amount)
    |> Map.new(fn {unit, amounts} -> {unit, Enum.sum(amounts)} end)
  end

  defp workloads(rows), do: rows |> Enum.map(& &1.workload_id) |> Enum.uniq() |> length()
end
