defmodule ControlPlane.QueryPlansTest do
  @moduledoc """
  The queries made on every intake, revision, diagnosed failure and settle pass use an index
  and read only what they use. The plans are the database's own, over enough rows that reading
  them all would not be chosen.
  """

  use ControlPlane.DataCase

  import ControlPlane.Fixtures

  alias ControlPlane.{Diagnoses, Repo, Workload, Workloads}

  # About a month and a half of production's rate on 2026-12-01 (899 runs in eight days).
  @rows 5_000

  setup do
    document = workload()
    now = DateTime.utc_now()

    1..@rows
    |> Enum.map(fn n ->
      %{
        id: Ecto.UUID.generate(),
        repository: "o/r",
        ticket_number: n,
        state: if(n <= 30, do: "pushed", else: "completed"),
        workload: document,
        # One run in two hundred was diagnosed with a cause in the system.
        record:
          if(rem(n, 200) == 0,
            do: %{"diagnosis" => %{"harness" => true, "cause" => "tests-too-slow"}},
            else: %{}
          ),
        inserted_at: DateTime.add(now, -n, :second),
        updated_at: DateTime.add(now, -n, :second)
      }
    end)
    |> Enum.chunk_every(1_000)
    |> Enum.each(&Repo.insert_all(Workload, &1))

    Repo.query!("ANALYZE workloads")
    :ok
  end

  defp plan(query), do: Repo.explain(:all, query)
  defp sql(query), do: Repo.to_sql(:all, query) |> elem(0)

  test "the diagnosis queries use the index of diagnosed runs" do
    for query <- [Diagnoses.known_causes_query(), Diagnoses.stopped_by_query("tests-too-slow")] do
      assert plan(query) =~ "workloads_diagnosed_index", plan(query)
    end
  end

  test "the tickets a cause stopped are read without their requests or whole records" do
    refute sql(Diagnoses.stopped_by_query("x")) =~ ~r/w0\."workload"/
    refute sql(Diagnoses.stopped_by_query("x")) =~ ~r/w0\."record",/
  end

  test "a pass over pushed branches takes a bounded number, the longest untried first" do
    taken = Workloads.awaiting_pull_request()

    assert length(taken) == 20
    assert Enum.map(taken, & &1.ticket_number) == Enum.to_list(30..11//-1)
    assert plan(Workloads.awaiting_pull_request_query()) =~ "Index"
    refute sql(Workloads.awaiting_pull_request_query()) =~ ~r/w0\."(workload|record)"/
  end
end
