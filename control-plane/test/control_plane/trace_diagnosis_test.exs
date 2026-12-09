defmodule ControlPlane.TraceDiagnosisTest do
  @moduledoc """
  A diagnosis reads a ticket's trace and names a category from a fixed table of rules, the first
  that matches, and cites the spans it rests on. It is not a model's reading: the same tree gives
  the same answer, and every span it cites is in the tree.
  """

  use ExUnit.Case, async: true

  alias ControlPlane.TraceDiagnosis

  @t0 ~U[2026-12-05 08:00:00.000000Z]

  defp span(id, name, kind, start, attributes, children) do
    %{
      id: id,
      parent_id: nil,
      name: name,
      kind: kind,
      start: DateTime.add(@t0, start, :second),
      end: DateTime.add(@t0, start + 10, :second),
      status: "unset",
      status_message: nil,
      attributes: Map.put(attributes, "heph.span.kind", kind),
      children: children
    }
  end

  defp run(id, start, state, attributes \\ %{}, children \\ []) do
    span(
      id,
      "implementation",
      "run",
      start,
      Map.merge(
        %{
          "heph.workload.state" => state,
          "heph.workload.kind" => "implementation",
          "heph.cause.kind" => "approved"
        },
        attributes
      ),
      children
    )
  end

  defp gate(id, name, outcome),
    do:
      span(
        id,
        "gate #{name}",
        "gate",
        1,
        %{
          "heph.gate.name" => name,
          "heph.gate.outcome" => outcome
        },
        []
      )

  defp trace(runs),
    do: %{
      trace_id: "t",
      root: span("root", "ticket x#1", "ticket", 0, %{}, runs),
      not_recorded: []
    }

  defp diagnose(runs), do: TraceDiagnosis.of(trace(runs))

  defp ids(diagnosis), do: Enum.map(diagnosis.cites, & &1.id)

  test "a run that stopped to ask a person is human input, citing that run" do
    d = diagnose([run("r1", 0, "blocked")])
    assert {d.category, d.rule} == {"human_input", 1}
    assert ids(d) == ["r1"]
  end

  test "a run a person cancelled is human input too" do
    assert diagnose([run("r1", 0, "cancelled")]).category == "human_input"
  end

  test "a run that ran out of time is timed out, citing the run" do
    d = diagnose([run("r1", 0, "timed_out")])
    assert {d.category, d.rule} == {"timed_out", 2}
    assert ids(d) == ["r1"]
  end

  test "a run that failed at a gate is gate failed, citing the gate and the run" do
    d =
      diagnose([
        run("r1", 0, "failed", %{}, [gate("g1", "format", "passed"), gate("g2", "test", "failed")])
      ])

    assert {d.category, d.rule} == {"gate_failed", 3}
    assert Enum.sort(ids(d)) == ["g2", "r1"]
    assert d.said =~ "test"
  end

  test "a run that failed in a revision for a moved base is base moved" do
    d = diagnose([run("r1", 0, "failed", %{"heph.cause.kind" => "base_moved"})])
    assert {d.category, d.rule} == {"base_moved", 4}
  end

  test "a run that failed with no gate that failed is a runtime failure" do
    d =
      diagnose([
        run("r1", 0, "failed", %{"heph.workload.reason" => "the agent exited with code 1"}, [
          gate("g1", "format", "passed")
        ])
      ])

    assert {d.category, d.rule} == {"runtime_failure", 5}
    assert ids(d) == ["r1"]
  end

  test "a review that asked for a revision is review blocked, citing the review" do
    review =
      run("r2", 20, "completed", %{
        "heph.workload.kind" => "review",
        "heph.verdict" => "needs_revision"
      })

    d = diagnose([run("r1", 0, "completed"), review])
    assert {d.category, d.rule} == {"review_blocked", 6}
    assert ids(d) == ["r2"]
  end

  test "a revision still waiting that was made for a blocking review is review blocked, citing it and the run it revises" do
    waiting =
      run("r3", 40, "queued", %{
        "heph.workload.kind" => "revision",
        "heph.cause.kind" => "review_blocked",
        "heph.cause.parent" => "r1"
      })

    d = diagnose([run("r1", 0, "completed"), waiting])
    assert {d.category, d.rule} == {"review_blocked", 7}
    assert "r3" in ids(d)
  end

  test "a run that is still going for a first approval, or one that completed, is none" do
    assert diagnose([run("r1", 0, "running")]).category == "none"
    d = diagnose([run("r1", 0, "completed")])
    assert d.category == "none"
    assert ids(d) == ["r1"]
  end

  test "only the latest run is looked at, so an old failure that was since mended is not blamed" do
    d =
      diagnose([
        run("r1", 0, "failed", %{}, [gate("g1", "test", "failed")]),
        run("r2", 50, "completed")
      ])

    assert d.category == "none"
  end

  test "a state the rules do not know is unknown and says so" do
    d = diagnose([run("r1", 0, "not_needed")])
    assert d.category == "unknown"
    assert d.said =~ "no rule"
  end

  test "a ticket with no run is unknown and cites nothing" do
    d = diagnose([])
    assert d.category == "unknown"
    assert d.cites == []
  end

  test "every category the rules can name is on the list, and each cited id is in the tree" do
    for state <- ~w(blocked cancelled timed_out failed completed running not_needed) do
      d = diagnose([run("r1", 0, state, %{}, [gate("g1", "test", "failed")])])
      assert d.category in TraceDiagnosis.categories()
      assert Enum.all?(ids(d), &(&1 in ["r1", "g1"]))
    end
  end

  test "the same tree gives the same answer" do
    tree = [run("r1", 0, "failed", %{}, [gate("g1", "test", "failed")])]
    assert diagnose(tree) == diagnose(tree)
  end
end
