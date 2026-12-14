defmodule ControlPlane.SpendApproverTest do
  @moduledoc """
  What an approver spent, and what every approver spent, are read from the ledger as it is read
  by approver (`ControlPlane.SpendLedger`), so that a row written before the approver was kept
  counts as it does after. Attribution is by workload: a ticket two people approved is split.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures
  import ControlPlane.SpendFixtures

  alias ControlPlane.{Repo, Spend, SpendEntry}

  @repo "erinversfeldcodes/gazebolang"

  defp now_iso, do: DateTime.to_iso8601(DateTime.utc_now())

  defp spent_by(approver, ticket, costs, opts \\ []),
    do: spent(ticket, costs, [approver: approver, at: now_iso()] ++ opts)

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
      repository: @repo,
      ticket_number: 12,
      occurred_at: now,
      recorded_at: now
    }
  end

  # A workload approved by this login whose rows are old: they carry no approver.
  defp old_rows_of(approver, usd, tokens) do
    {:ok, created} =
      workload()
      |> put_in(["approval"], %{"approvedBy" => approver, "approvedAt" => "2026-11-17T12:00:00Z"})
      |> ControlPlane.Workloads.create()

    Repo.insert_all(SpendEntry, [
      old_row(created.id, "usd", usd),
      old_row(created.id, "tokens", tokens)
    ])

    created
  end

  @nothing %{totals: %{}, by_kind: %{}, workloads: 0}

  describe "Spend.approver/2" do
    test "has the totals, the kinds of step and the workloads of that login" do
      spent_by("Maintainer", 12, [usd(0.9)],
        steps: [
          %{"kind" => "KIND_IMPLEMENTATION", "costs" => [usd(0.6)]},
          %{"kind" => "KIND_REVIEW", "lens" => "rust", "round" => 1, "costs" => [usd(0.3)]}
        ]
      )

      spent_by("Maintainer", 13, [usd(0.1)])
      spent_by("Other", 14, [usd(7.0)])

      result = Spend.approver(@repo, "maintainer")

      assert_in_delta result.totals["usd"], 1.0, 1.0e-9
      assert result.workloads == 2
      assert_in_delta result.by_kind["implementation"]["usd"], 0.7, 1.0e-9
      assert_in_delta result.by_kind["review"]["usd"], 0.3, 1.0e-9
    end

    test "keeps dollars and tokens apart" do
      spent_by("maintainer", 12, [usd(0.5), tokens(1000.0)])

      assert Spend.approver(@repo, "maintainer").totals == %{"usd" => 0.5, "tokens" => 1000.0}
    end

    test "finds a login whatever its case" do
      spent_by("Maintainer", 12, [usd(0.5)])

      for login <- ["maintainer", "MAINTAINER", "Maintainer"] do
        assert Spend.approver(@repo, login).totals == %{"usd" => 0.5}, login
      end
    end

    test "has nothing for a login that spent nothing" do
      spent_by("maintainer", 12, [usd(0.5)])

      assert Spend.approver(@repo, "nobody") == @nothing
    end

    test "has nothing in a repository with no rows" do
      assert Spend.approver(@repo, "maintainer") == @nothing
    end

    test "counts only its own repository" do
      spent_by("maintainer", 12, [usd(0.5)])
      spent_by("maintainer", 12, [usd(9.0)], repository: "owner/name")

      assert Spend.approver(@repo, "maintainer").totals == %{"usd" => 0.5}
    end

    test "counts an old row, which carries no approver, as its workload's approver's" do
      old_rows_of("Maintainer", 0.5, 1000.0)
      spent_by("maintainer", 12, [usd(1.5)])

      result = Spend.approver(@repo, "maintainer")

      assert result.totals == %{"usd" => 2.0, "tokens" => 1000.0}
      assert result.workloads == 2
    end
  end

  describe "Spend.by_approver/2" do
    test "has every approver's totals, each unit on its own, the one who spent most first" do
      spent_by("small", 12, [usd(0.5), tokens(100.0)])
      spent_by("Big", 13, [usd(2.0), tokens(5.0)])

      assert [
               %{approver: "big", totals: %{"usd" => 2.0, "tokens" => 5.0}, workloads: 1},
               %{approver: "small", totals: %{"usd" => 0.5, "tokens" => 100.0}, workloads: 1}
             ] = Spend.by_approver(@repo, 7)
    end

    test "shows the unattributed explicitly, with an approver of nil" do
      spent_by("maintainer", 12, [usd(0.5)])
      spent(13, [usd(0.25)], at: now_iso(), unapproved: true)

      rows = Spend.by_approver(@repo, 7)

      assert %{approver: nil, totals: %{"usd" => 0.25}, workloads: 1} =
               Enum.find(rows, &is_nil(&1.approver))

      assert length(rows) == 2
    end

    test "splits a ticket two people approved by workload" do
      spent_by("alice", 12, [usd(0.5), tokens(1000.0)])

      spent_by("bob", 12, [usd(0.25), tokens(400.0)],
        revision: %{"pullRequestNumber" => "52", "branch" => "heph/x", "attempt" => 1}
      )

      by = Map.new(Spend.by_approver(@repo, 7), &{&1.approver, &1.totals})

      assert by == %{
               "alice" => %{"usd" => 0.5, "tokens" => 1000.0},
               "bob" => %{"usd" => 0.25, "tokens" => 400.0}
             }

      assert_in_delta Spend.ticket(@repo, 12).totals["usd"], 0.75, 1.0e-9
    end

    test "has nothing in a repository with no rows" do
      assert Spend.by_approver(@repo, 7) == []
    end

    test "leaves out what was spent before the window" do
      spent_by("maintainer", 12, [usd(0.5)])
      spent(13, [usd(9.0)], approver: "maintainer", at: "2020-01-01T00:00:00Z")

      assert [%{approver: "maintainer", totals: %{"usd" => 0.5}}] = Spend.by_approver(@repo, 7)
    end

    for unit <- ["usd", "tokens"] do
      test "the approvers and the unattributed add up to the ledger's #{unit}, old rows and new" do
        unit = unquote(unit)

        old_rows_of("Maintainer", 0.5, 1000.0)
        spent_by("Maintainer", 12, [usd(1.5), tokens(2000.0)])
        spent_by("Other", 13, [usd(0.125), tokens(50.0)])
        spent(14, [usd(0.25), tokens(500.0)], at: now_iso(), unapproved: true)
        # A row whose workload is gone is nobody's, and is still in the total.
        Repo.insert_all(SpendEntry, [old_row(Ecto.UUID.generate(), unit, 0.0625)])
        # Another repository's is not in this one's.
        spent_by("Other", 15, [usd(33.0), tokens(33.0)], repository: "owner/name")

        rows = Spend.by_approver(@repo, 7)
        shares = for %{totals: totals} <- rows, Map.has_key?(totals, unit), do: totals[unit]

        ledger =
          Repo.one(
            from(e in SpendEntry,
              where: e.repository == ^@repo and e.unit == ^unit,
              select: sum(e.amount)
            )
          )

        assert Enum.any?(rows, &is_nil(&1.approver))
        assert_in_delta Enum.sum(shares), ledger, 1.0e-9
      end
    end
  end

  describe "Spend.report/3" do
    test "tells what an approver spent, with each kind of step" do
      spent_by("Maintainer", 12, [usd(0.9)],
        steps: [
          %{"kind" => "KIND_IMPLEMENTATION", "costs" => [usd(0.6)]},
          %{"kind" => "KIND_REVIEW", "lens" => "rust", "round" => 1, "costs" => [usd(0.3)]}
        ]
      )

      text = Spend.report(@repo, {:approver, "MAINTAINER"})

      assert text =~ "Approver maintainer in #{@repo}: $0.900 across 1 workload"
      assert text =~ ~r/the implementation\s+\$0\.600/
      assert text =~ ~r/reviewing\s+\$0\.300/
    end

    test "says plainly when a login spent nothing" do
      assert Spend.report(@repo, {:approver, "nobody"}) ==
               "Nothing has been spent in #{@repo} on work approved by nobody."
    end

    test "tells every approver, naming the unattributed" do
      spent_by("maintainer", 12, [usd(0.5), tokens(10.0)])
      spent(13, [usd(0.25)], at: now_iso(), unapproved: true)

      text = Spend.report(@repo, {:approvers, 7})

      assert text =~ "Spent in #{@repo} over the last 7 days, by approver:"
      assert text =~ ~r/maintainer\s+\$0\.500, 10 tokens \(1 workload\)/
      assert text =~ ~r/unattributed\s+\$0\.250 \(1 workload\)/
    end

    test "says plainly when nothing was spent in the window" do
      assert Spend.report(@repo, {:approvers, 7}) ==
               "Nothing has been spent in #{@repo} in the last 7 days."
    end
  end

  describe "reading through the ledger as it is read by approver" do
    @source Path.expand("../../lib/control_plane/spend_approver.ex", __DIR__)

    # What a reader of spend by approver must not name: the table beneath the view.
    defp violations(source),
      do: Regex.scan(~r/SpendEntry|spend_entries/, source) |> List.flatten()

    test "no roll-up by approver reads the table, only SpendLedger.entries/0" do
      source = File.read!(@source)

      assert violations(source) == []
      assert source =~ "SpendLedger.entries()"
    end

    test "the guard sees a roll-up that reads the table" do
      planted = """
      def approver(repository, login),
        do: Repo.all(from e in SpendEntry, where: e.repository == ^repository)
      def other, do: Repo.all("spend_entries")
      """

      assert violations(planted) == ["SpendEntry", "spend_entries"]
    end
  end
end
