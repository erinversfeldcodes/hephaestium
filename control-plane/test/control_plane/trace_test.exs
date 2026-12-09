defmodule ControlPlane.TraceTest do
  @moduledoc """
  A workload is a span: its steps and gates are its children, and what each step cost is on it
  as the unit and the amount. The spans are made when the run's record is kept, with ids derived
  from the workload so that keeping it twice makes the same spans, and they go nowhere unless an
  endpoint is set.
  """

  use ControlPlane.DataCase, async: false

  import ControlPlane.Fixtures

  import Ecto.Query

  alias ControlPlane.{Events, Repo, Trace, Workloads}
  alias ControlPlane.Trace.Memory

  @base ~U[2026-12-05 08:00:00.000000Z]

  setup do
    start_supervised!(Memory)
    saved = Application.fetch_env(:control_plane, :otel)

    Application.put_env(:control_plane, :otel,
      endpoint: "http://collector.test:4318",
      exporter: Memory
    )

    on_exit(fn ->
      case saved do
        {:ok, value} -> Application.put_env(:control_plane, :otel, value)
        :error -> Application.delete_env(:control_plane, :otel)
      end
    end)

    :ok
  end

  defp at(seconds), do: DateTime.add(@base, seconds, :second)

  # A run that made its change, was read under one lens, and revised for what the reading found.
  defp run_with_a_reading_and_a_revision do
    {:ok, workload} = Workloads.create(workload())
    id = workload.id

    stream = [
      {1, started(), 0},
      {2, workspace_ready(), 1},
      {3, %{"stepStarted" => %{"kind" => "KIND_IMPLEMENTATION", "round" => 0}}, 2},
      {4, gate_started("format"), 30},
      {5, gate_finished("format"), 33},
      {6, %{"stepFinished" => %{"kind" => "KIND_IMPLEMENTATION", "round" => 0}}, 60},
      {7, %{"stepStarted" => %{"kind" => "KIND_REVIEW", "round" => 1, "lens" => "elixir"}}, 61},
      {8,
       %{
         "stepFinished" => %{
           "kind" => "KIND_REVIEW",
           "round" => 1,
           "lens" => "elixir",
           "verdict" => "needs_revision"
         }
       }, 90},
      {9, %{"stepStarted" => %{"kind" => "KIND_REVISION", "round" => 1}}, 91},
      {10, %{"stepFinished" => %{"kind" => "KIND_REVISION", "round" => 1}}, 150},
      {11, finished(), 160}
    ]

    for {sequence, kind, seconds} <- stream do
      {:ok, _} = Events.append(id, event(id, sequence, kind, at(seconds)))
    end

    usd = fn amount ->
      %{"unit" => "COST_UNIT_USD", "amount" => amount, "source" => "SOURCE_REPORTED_BY_RUNTIME"}
    end

    tokens = fn amount ->
      %{
        "unit" => "COST_UNIT_TOKENS",
        "amount" => amount,
        "source" => "SOURCE_REPORTED_BY_RUNTIME"
      }
    end

    record = %{
      "startedAt" => DateTime.to_iso8601(at(0)),
      "finishedAt" => DateTime.to_iso8601(at(160)),
      "outcome" => "OUTCOME_COMPLETED",
      "costs" => [usd.(0.9), tokens.(5000)],
      "steps" => [
        %{"kind" => "KIND_IMPLEMENTATION", "round" => 0, "costs" => [usd.(0.5), tokens.(3000)]},
        %{
          "kind" => "KIND_REVIEW",
          "round" => 1,
          "lens" => "elixir",
          "verdict" => "needs_revision",
          "costs" => [usd.(0.1)],
          "models" => ["claude-opus"]
        },
        %{"kind" => "KIND_REVISION", "round" => 1, "costs" => [usd.(0.3), tokens.(2000)]}
      ]
    }

    {id, record}
  end

  defp by_name(spans), do: Map.new(spans, &{&1.name, &1})

  test "a run with a reading and a revision is one span with a child for each step and each gate" do
    {id, record} = run_with_a_reading_and_a_revision()
    Workloads.keep_record(id, record)

    spans = Memory.spans()
    [root] = Enum.filter(spans, &(&1.name == "implementation"))
    children = Enum.filter(spans, &(&1.parent_span_id == root.span_id))

    assert Enum.map(children, & &1.name) |> Enum.sort() ==
             ["gate format", "step implementation", "step review elixir", "step revision"]

    assert root.start_time == at(0)
    assert root.end_time == at(160)
    assert root.attributes["heph.workload.id"] == id
    assert root.status == :ok

    named = by_name(spans)
    assert named["step review elixir"].start_time == at(61)
    assert named["step review elixir"].end_time == at(90)
    assert named["step review elixir"].attributes["heph.step.verdict"] == "needs_revision"
    assert named["step review elixir"].attributes["heph.step.lens"] == "elixir"
    assert named["gate format"].attributes["heph.gate.outcome"] == "passed"
  end

  test "the unit and the amount of each cost are attributes of the step that spent it and of the run" do
    {id, record} = run_with_a_reading_and_a_revision()
    Workloads.keep_record(id, record)

    named = by_name(Memory.spans())

    assert named["step implementation"].attributes["heph.cost.unit"] == ["usd", "tokens"]
    assert named["step implementation"].attributes["heph.cost.amount"] == [0.5, 3000.0]
    assert named["step review elixir"].attributes["heph.cost.unit"] == ["usd"]
    assert named["step review elixir"].attributes["heph.cost.amount"] == [0.1]
    assert named["step revision"].attributes["heph.cost.amount"] == [0.3, 2000.0]
    assert named["implementation"].attributes["heph.cost.unit"] == ["usd", "tokens"]
    assert named["implementation"].attributes["heph.cost.amount"] == [0.9, 5000.0]
    assert named["step review elixir"].attributes["heph.models"] == ["claude-opus"]
  end

  test "keeping the record again makes the same spans, so a re-delivery adds none" do
    {id, record} = run_with_a_reading_and_a_revision()
    Workloads.keep_record(id, record)
    Workloads.keep_record(id, record)

    [first, second] = Memory.batches()

    assert Enum.map(first, &{&1.trace_id, &1.span_id}) ==
             Enum.map(second, &{&1.trace_id, &1.span_id})

    assert length(Enum.uniq_by(first, & &1.span_id)) == length(first)
  end

  test "the ids come from the workload and the ticket and nothing that changes between runs" do
    {id, _record} = run_with_a_reading_and_a_revision()

    assert Trace.span_id("workload", id) == Trace.span_id("workload", id)
    refute Trace.span_id("workload", id) == Trace.span_id("workload", Ecto.UUID.generate())
    assert String.length(Trace.span_id("workload", id)) == 16
    assert String.length(Trace.trace_id("a/b", 12)) == 32
    assert Trace.trace_id("a/b", 12) == Trace.trace_id("a/b", 12)
    refute Trace.trace_id("a/b", 12) == Trace.trace_id("a/b", 13)

    assert Enum.all?(
             Memory.spans(),
             &(&1.trace_id == Trace.trace_id("erinversfeldcodes/hephaestium", 1))
           )
  end

  test "a failed run's span says it failed, with the reason" do
    {:ok, workload} = Workloads.create(workload())

    Repo.update_all(from(w in ControlPlane.Workload, where: w.id == ^workload.id),
      set: [state: "failed", reason: "a gate failed"]
    )

    Workloads.keep_record(workload.id, %{
      "startedAt" => DateTime.to_iso8601(at(0)),
      "finishedAt" => DateTime.to_iso8601(at(40)),
      "outcome" => "OUTCOME_FAILED"
    })

    [span] = Memory.spans()
    assert span.status == {:error, "a gate failed"}
  end

  test "with no endpoint set nothing is exported and the events are not even read" do
    {id, record} = run_with_a_reading_and_a_revision()
    Application.put_env(:control_plane, :otel, [])

    Workloads.keep_record(id, record)

    assert Memory.batches() == []
  end

  test "an exporter that fails does not fail keeping the record" do
    {id, record} = run_with_a_reading_and_a_revision()

    defmodule Broken do
      @behaviour ControlPlane.Trace.Exporter
      def export(_spans, _endpoint), do: {:error, "the collector is down"}
    end

    Application.put_env(:control_plane, :otel,
      endpoint: "http://collector.test:4318",
      exporter: Broken
    )

    assert Workloads.keep_record(id, record) == :ok
    assert Workloads.get(id).record["outcome"] == "OUTCOME_COMPLETED"
  end

  describe "what goes wrong while making or sending spans" do
    import ExUnit.CaptureLog

    test "a bug in making them is told as an error with where it was, and still does not fail keeping the record" do
      {:ok, workload} = Workloads.create(workload())

      log =
        capture_log([level: :error], fn ->
          # A step that is not a step: what makes spans from it has a fault of its own.
          assert Workloads.keep_record(workload.id, %{"steps" => ["not a step"]}) == :ok
        end)

      assert log =~ "a fault in making the spans of #{workload.id}"
      assert log =~ "trace.ex", "the place of the fault is in the log"
      assert Memory.batches() == []
      assert Workloads.get(workload.id).record["steps"] == ["not a step"]
    end

    test "an exporter that raises does not fail keeping the record either" do
      {id, record} = run_with_a_reading_and_a_revision()

      defmodule Raising do
        @behaviour ControlPlane.Trace.Exporter
        def export(_spans, _endpoint), do: raise("the collector's client crashed")
      end

      Application.put_env(:control_plane, :otel,
        endpoint: "http://collector.test:4318",
        exporter: Raising
      )

      assert Workloads.keep_record(id, record) == :ok
      assert Workloads.get(id).record["outcome"] == "OUTCOME_COMPLETED"
    end
  end
end
