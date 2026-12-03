defmodule ControlPlane.WorkloadDocumentsTest do
  @moduledoc """
  The queries that list workloads select the documents (`workload` and `record`) only for the
  parts a caller reads, since each is large and every pass reads them over the network (#443).
  What is not asked for is empty, so a caller that reads it finds it missing and not stale.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Repo, Workload, Workloads}

  @repo "erinversfeldcodes/gazebolang"
  @settled ~U[2026-11-20 00:00:00Z]

  # A workload of ticket 12 with a large record, kept as it would be when it had finished.
  defp kept(extra_workload \\ %{}, record \\ %{}) do
    {:ok, created} = Workloads.create(Map.merge(workload(), extra_workload))
    big = String.duplicate("x", 5_000)

    record =
      Map.merge(
        %{
          "gates" => [%{"name" => "g", "output" => big}],
          "steps" => [%{"kind" => "KIND_REVIEW", "round" => 1}],
          "pullRequest" => %{"url" => "https://github.com/#{@repo}/pull/9"}
        },
        record
      )

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [record: record, settled_at: @settled, updated_at: DateTime.utc_now()]
    )

    Workloads.get(created.id)
  end

  test "a ticket's workloads are listed with no document when none is asked for" do
    made = kept()

    assert [%Workload{id: id, state: state, workload: workload, record: record}] =
             Workloads.for_ticket(@repo, 12, [])

    assert id == made.id and state == made.state
    assert workload == %{} and record == %{}
  end

  test "only the parts asked for are there, and a part only named as present is empty" do
    kept(%{"completeness" => %{"skillDocument" => String.duplicate("s", 5_000)}}, %{
      "completeness" => %{"verdict" => "owed"}
    })

    assert [%Workload{workload: workload, record: record}] =
             Workloads.for_ticket(@repo, 12,
               workload: ["approval"],
               present: ["completeness"],
               record: ["completeness"]
             )

    assert Map.keys(workload) |> Enum.sort() == ["approval", "completeness"]
    assert workload["completeness"] == %{}, "present, not its text"
    assert workload["approval"] == workload()["approval"]
    assert record == %{"completeness" => %{"verdict" => "owed"}}
  end

  # What leaves the database is the columns of each result, so those are what is read, and not
  # the text of the statement. Each query run while the function runs is kept.
  defp columns_returned(fun) do
    test = self()
    id = {__MODULE__, System.unique_integer()}

    :telemetry.attach(
      id,
      [:control_plane, :repo, :query],
      fn _event, _measurements, meta, _config ->
        case meta.result do
          {:ok, %{columns: columns}} when is_list(columns) -> send(test, {:columns, columns})
          _ -> :ok
        end
      end,
      nil
    )

    try do
      fun.()
    after
      :telemetry.detach(id)
    end

    receive_all([])
  end

  defp receive_all(found) do
    receive do
      {:columns, columns} -> receive_all([columns | found])
    after
      0 -> Enum.reverse(found)
    end
  end

  test "no listing returns a document column when none is asked for" do
    kept()
    since = DateTime.add(@settled, -86_400)

    for listing <- [
          fn -> Workloads.for_ticket(@repo, 12, []) end,
          fn -> Workloads.evaluations([@repo], []) end,
          fn -> Workloads.steps([@repo], []) end,
          fn -> Workloads.for_change(@repo, 9, []) end,
          fn -> Workloads.awaiting_settlement(@repo, []) end,
          fn -> Workloads.awaiting_settlement_listed() end,
          fn -> Workloads.settled_with_pull_request([@repo], since, []) end,
          fn -> Workloads.settled_pull_requests(since, []) end
        ] do
      results = columns_returned(listing)

      assert Enum.any?(results, &("id" in &1)), "the workloads were listed: #{inspect(results)}"

      for columns <- results do
        refute "workload" in columns, inspect(columns)
        refute "record" in columns, inspect(columns)
      end
    end
  end

  test "a push to a base branch, and a pass of settling, read a document only for the one settled" do
    kept()

    # A pull request that is not behind its base is looked at and left, so each is read in full
    # one by one, and the listing before it holds none.
    results = columns_returned(fn -> ControlPlane.Settle.stale(@repo) end)

    listing = Enum.find(results, &("settled_at" in &1 and "id" in &1))
    assert listing, inspect(results)
    refute "workload" in listing
    refute "record" in listing
  end

  test "asking for everything gives everything, as before" do
    made = kept()

    assert [%Workload{workload: workload, record: record}] = Workloads.for_ticket(@repo, 12)
    assert workload == made.workload and record == made.record
  end

  test "the evaluations of a repository are listed with no document when none is asked for" do
    kept(%{"completeness" => %{"skillDocument" => "s"}}, %{
      "completeness" => %{"verdict" => "met"}
    })

    assert [%Workload{workload: %{}, record: %{}} = slim] = Workloads.evaluations([@repo], [])
    assert slim.workload == %{} and slim.record == %{}
  end

  test "the steps of the questioning are listed with no document when none is asked for" do
    kept(%{"gap" => %{"step" => "question"}})

    assert [%Workload{workload: workload, record: record}] = Workloads.steps([@repo], [])
    assert workload == %{} and record == %{}
  end

  test "the settled workloads that opened a pull request are listed with no document" do
    kept()

    assert [%Workload{workload: workload, record: record}] =
             Workloads.settled_with_pull_request([@repo], DateTime.add(@settled, -86_400), [])

    assert workload == %{} and record == %{}
  end

  test "the workloads of a change, and those awaiting settlement, are listed with no document" do
    made = kept()

    Repo.update_all(from(w in Workload, where: w.id == ^made.id),
      set: [settled_at: nil, state: "completed"]
    )

    assert [%Workload{id: id, workload: workload, record: record}] =
             Workloads.for_change(@repo, 9, [])

    assert id == made.id and workload == %{} and record == %{}

    assert [%Workload{workload: workload, record: record}] =
             Workloads.awaiting_settlement(@repo, [])

    assert workload == %{} and record == %{}
  end

  test "a workload found without its documents can be had in full" do
    made = kept()
    [slim] = Workloads.for_ticket(@repo, 12, [])

    assert [full] = Workloads.in_full([slim])
    assert full.workload == made.workload and full.record == made.record
  end
end
