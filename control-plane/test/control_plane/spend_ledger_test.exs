defmodule ControlPlane.SpendLedgerTest do
  @moduledoc """
  Every ledger row has an approver or an explicit nil, whether it carries one (written since
  the column) or not (written before it, when it is the approver of its workload, found by a
  join at read time). No row is changed to give it one.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Repo, SpendEntry, SpendLedger, Workload, Workloads}

  @usd %{"unit" => "COST_UNIT_USD", "source" => "SOURCE_REPORTED_BY_RUNTIME"}
  @tokens %{"unit" => "COST_UNIT_TOKENS", "source" => "SOURCE_REPORTED_BY_RUNTIME"}

  @kinds [
    {"review", %{"pullRequestNumber" => "52", "lens" => "rust", "lensDocument" => "x"}},
    {"completeness", %{"skill" => "x"}},
    {"gap", %{"skill" => "x", "because" => "y"}},
    {"revision", %{"pullRequestNumber" => "52", "branch" => "heph/12-a-fix"}}
  ]

  defp approved_by(workload, login),
    do:
      put_in(workload, ["approval"], %{
        "approvedBy" => login,
        "approvedAt" => "2026-11-17T12:00:00Z"
      })

  defp unapproved(workload), do: Map.delete(workload, "approval")

  defp made(edit) do
    {:ok, created} = Workloads.create(edit.(workload()))
    created
  end

  # A row as the ledger wrote it before the approver column: none on it.
  defp old_row(workload_id, unit, amount) do
    now = DateTime.utc_now()

    %{
      id: Ecto.UUID.generate(),
      workload_id: workload_id,
      step: 0,
      kind: "implementation",
      round: 0,
      unit: unit,
      source: "reported",
      amount: amount,
      repository: "erinversfeldcodes/gazebolang",
      ticket_number: 12,
      occurred_at: now,
      recorded_at: now
    }
  end

  # Rows written since the column, through the ledger itself.
  defp new_rows(workload, costs) do
    :ok =
      Workloads.keep_record(workload.id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "finishedAt" => "2026-11-22T07:00:00Z",
        "costs" => costs
      })
  end

  defp usd(amount), do: Map.put(@usd, "amount", amount)
  defp tokens(amount), do: Map.put(@tokens, "amount", amount)

  defp approver_of(workload_id) do
    SpendLedger.entries()
    |> where([e], e.workload_id == ^workload_id)
    |> select([e], e.approver)
    |> Repo.all()
    |> Enum.uniq()
  end

  defp stored_approver_of(workload_id) do
    Repo.all(from e in SpendEntry, where: e.workload_id == ^workload_id, select: e.approver)
    |> Enum.uniq()
  end

  # A ledger of old rows (a workload that carries an approval, one that carries none, a
  # review that takes the implementing workload's, one whose workload is gone) and new rows.
  defp ledger do
    implementing = made(&approved_by(&1, "ErinVersfeldCodes"))
    unapproved = made(&(&1 |> unapproved() |> put_in(["ticket", "number"], "77")))

    review =
      made(
        &(&1
          |> unapproved()
          |> Map.put("review", %{"pullRequestNumber" => "52", "lens" => "rust"}))
      )

    pruned = Ecto.UUID.generate()
    recorded = made(&approved_by(&1, "Maintainer"))

    Repo.insert_all(SpendEntry, [
      old_row(implementing.id, "usd", 0.5),
      old_row(implementing.id, "tokens", 1000.0),
      old_row(unapproved.id, "usd", 0.25),
      old_row(unapproved.id, "tokens", 500.0),
      old_row(review.id, "usd", 0.125),
      old_row(review.id, "tokens", 250.0),
      old_row(pruned, "usd", 0.0625),
      old_row(pruned, "tokens", 125.0)
    ])

    new_rows(recorded, [usd(1.5), tokens(2000.0)])

    %{
      implementing: implementing,
      unapproved: unapproved,
      review: review,
      pruned: pruned,
      recorded: recorded
    }
  end

  defp total(unit),
    do: Repo.one(from e in SpendEntry, where: e.unit == ^unit, select: sum(e.amount)) || 0.0

  describe "an approver for every row" do
    test "an old row takes the approver of its workload, in lower case" do
      %{implementing: implementing} = ledger()

      assert stored_approver_of(implementing.id) == [nil]
      assert approver_of(implementing.id) == ["erinversfeldcodes"]
    end

    test "an old row whose workload carries no approval is explicitly nobody's" do
      %{unapproved: unapproved} = ledger()

      assert approver_of(unapproved.id) == [nil]
    end

    test "an old row of a workload that has been pruned is nobody's, and stays in the ledger" do
      %{pruned: pruned} = ledger()

      assert approver_of(pruned) == [nil]
      assert 2 == Repo.aggregate(from(e in SpendEntry, where: e.workload_id == ^pruned), :count)
    end

    test "an old row of a workload pruned after it was approved loses the approver" do
      %{implementing: implementing} = ledger()
      assert approver_of(implementing.id) == ["erinversfeldcodes"]

      Repo.delete_all(from(w in Workload, where: w.id == ^implementing.id))

      assert approver_of(implementing.id) == [nil]

      assert 2 ==
               Repo.aggregate(
                 from(e in SpendEntry, where: e.workload_id == ^implementing.id),
                 :count
               )
    end

    test "an old row of a review that carries no approval takes the implementing workload's" do
      %{review: review} = ledger()

      assert approver_of(review.id) == ["erinversfeldcodes"]
    end

    test "each kind that carries no approval takes the implementing workload's, as a new row does" do
      made(&approved_by(&1, "Maintainer"))

      for {kind, extra} <- @kinds do
        later = made(&(&1 |> unapproved() |> Map.put(kind, extra)))
        Repo.insert_all(SpendEntry, [old_row(later.id, "usd", 0.5)])

        assert approver_of(later.id) == ["maintainer"], kind
      end
    end

    test "each kind that carries an approval keeps its own" do
      made(&approved_by(&1, "Maintainer"))

      for {kind, extra} <- @kinds do
        later = made(&(&1 |> approved_by("Other") |> Map.put(kind, extra)))
        Repo.insert_all(SpendEntry, [old_row(later.id, "usd", 0.5)])

        assert approver_of(later.id) == ["other"], kind
      end
    end

    test "an implementing workload that carries no approval is nobody's, and another ticket's is not looked up" do
      made(&(&1 |> approved_by("Other") |> put_in(["ticket", "number"], "99")))
      later = made(&(&1 |> unapproved() |> Map.put("review", %{"lens" => "rust"})))
      Repo.insert_all(SpendEntry, [old_row(later.id, "usd", 0.5)])

      assert approver_of(later.id) == [nil]
    end

    test "a new row keeps the approver it was written with, whatever its workload now says" do
      %{recorded: recorded} = ledger()
      assert approver_of(recorded.id) == ["maintainer"]

      Repo.update_all(from(w in Workload, where: w.id == ^recorded.id),
        set: [workload: approved_by(recorded.workload, "SomeoneElse")]
      )

      assert approver_of(recorded.id) == ["maintainer"]
    end
  end

  describe "the sum over approvers and the unattributed is the ledger's total" do
    for unit <- ["usd", "tokens"] do
      test "in #{unit}, on its own" do
        ledger()
        unit = unquote(unit)

        by = SpendLedger.totals_by_approver()[unit]

        assert Map.has_key?(by, nil)
        assert Enum.sum(Map.values(by)) == total(unit)
      end
    end

    test "each approver's share is what their rows spent" do
      ledger()

      assert SpendLedger.totals_by_approver() == %{
               "usd" => %{
                 "erinversfeldcodes" => 0.5 + 0.125,
                 "maintainer" => 1.5,
                 nil => 0.25 + 0.0625
               },
               "tokens" => %{
                 "erinversfeldcodes" => 1000.0 + 250.0,
                 "maintainer" => 2000.0,
                 nil => 500.0 + 125.0
               }
             }
    end

    test "dollars and tokens are never added together" do
      ledger()

      assert Enum.sort(Map.keys(SpendLedger.totals_by_approver())) == ["tokens", "usd"]
    end

    test "a reader that sums only the rows carrying an approver does not reach the total" do
      ledger()

      naive =
        Repo.one(
          from e in SpendEntry,
            where: e.unit == "usd" and not is_nil(e.approver),
            select: sum(e.amount)
        )

      refute naive == total("usd")
    end
  end

  describe "no row is changed" do
    test "reading through the view leaves every row as it was written" do
      ledger()

      rows = fn ->
        Repo.query!("select ctid::text, xmin::text, * from spend_entries order by id").rows
      end

      before = rows.()

      SpendLedger.totals_by_approver()
      Repo.all(SpendLedger.entries())

      assert rows.() == before
      assert length(before) == 10
    end

    test "the view has the columns of the table, so a column added later is not lost to a reader" do
      columns = fn name ->
        Repo.query!(
          "select column_name from information_schema.columns where table_name = $1 order by column_name",
          [name]
        ).rows
      end

      assert columns.("spend_ledger") == columns.("spend_entries")
    end
  end
end
