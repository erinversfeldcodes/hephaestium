defmodule ControlPlane.RefusalsTest do
  @moduledoc """
  What the guardrails turned away, counted for each day from the run records. The executor writes
  each refusal it knows of on its run's record; this reads them, by the day each run ended.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Refusals, Repo, Workload, Workloads}

  @now ~U[2026-12-05 12:00:00Z]

  # A run that ended `days_ago` days before `@now`, with this record.
  defp ended(ticket, days_ago, record) do
    {:ok, created} =
      workload()
      |> put_in(["ticket", "number"], Integer.to_string(ticket))
      |> Map.put("id", Ecto.UUID.generate())
      |> Workloads.create()

    ended = DateTime.add(@now, -days_ago * 86_400, :second)

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [state: "completed", started_at: ended, finished_at: ended]
    )

    :ok = Workloads.keep_record(created.id, record)
    created.id
  end

  defp refused(layer, what), do: %{"layer" => layer, "what" => what, "why" => "a rule"}

  test "each day has its count, and by layer, from the runs that ended in it" do
    ended(1, 0, %{"refused" => [refused("tools", "Task"), refused("tools", "pkill x")]})
    ended(2, 0, %{"refused" => [refused("network", "WebFetch: https://e.example")]})
    ended(3, 2, %{"refused" => [refused("observation", "observe logs")]})
    ended(4, 1, %{"outcome" => "OUTCOME_COMPLETED"})

    report = Refusals.per_day(@now, 3)

    assert report.total == 4

    assert report.days == [
             %{day: ~D[2026-12-03], count: 1, by_layer: %{"observation" => 1}},
             %{day: ~D[2026-12-04], count: 0, by_layer: %{}},
             %{day: ~D[2026-12-05], count: 3, by_layer: %{"network" => 1, "tools" => 2}}
           ]
  end

  test "a run outside the days is not counted" do
    ended(5, 10, %{"refused" => [refused("tools", "Task")]})

    assert %{total: 0} = Refusals.per_day(@now, 3)
  end
end
