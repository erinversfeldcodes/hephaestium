defmodule ControlPlane.BoundedQueriesTest do
  @moduledoc """
  Where a figure used to be made by loading every row of a window and reducing it in Elixir, the
  database now makes it. Each test keeps the old reading as an oracle and shows the new one gives
  the same figure on seeded data.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query, only: [from: 2]

  alias ControlPlane.{Fixtures, LivenessBeat, Repo, Workload, Workloads}

  @unit LivenessBeat.seconds()

  describe "the marks that say the control plane was running" do
    # The old reading: every mark in the window, oldest first, counted and walked in Elixir.
    defp old_marks(from, to) do
      Repo.all(
        from b in LivenessBeat, where: b.at >= ^from and b.at < ^to, order_by: b.at, select: b.at
      )
    end

    defp old_gaps(beats, to, unit) do
      ends = beats ++ [to]

      beats
      |> Enum.zip(tl(ends))
      |> Enum.flat_map(fn {last, next} ->
        silent = DateTime.diff(next, last, :second) - unit
        if silent > unit, do: [%{from: DateTime.add(last, unit), seconds: silent}], else: []
      end)
      |> Enum.sort_by(&(-&1.seconds))
    end

    defp mark!(at), do: Repo.insert_all(LivenessBeat, [%{at: at}])

    # Marks every five minutes from `from`, except in the stretches named, which are minutes from
    # `from` as `{first_missing, last_missing}`.
    defp seed_marks(from, count, missing) do
      for n <- 0..(count - 1),
          minute = n * 5,
          not Enum.any?(missing, fn {a, b} -> minute >= a and minute <= b end) do
        mark!(DateTime.add(from, minute * 60, :second))
      end
    end

    @from ~U[2026-11-01 00:00:00.000000Z]

    for {name, missing, to_offset} <- [
          {"with no mark missing", [], 0},
          {"with one stretch missing in the middle", [{100, 160}], 0},
          {"with several stretches of different lengths, the longest not first",
           [{20, 30}, {200, 400}, {500, 540}, {700, 705}], 0},
          {"with the last marks missing before the window ends", [{900, 1100}], 7},
          {"with a window that ends between two marks", [{60, 90}], 3}
        ] do
      test "count and gaps are those of the old reading #{name}" do
        seed_marks(@from, 240, unquote(Macro.escape(missing)))
        to = DateTime.add(@from, 240 * 5 * 60 + unquote(to_offset) * 60 + 37, :second)
        to = %{to | microsecond: {123_456, 6}}

        beats = old_marks(@from, to)
        assert LivenessBeat.count_between(@from, to) == length(beats)

        old = old_gaps(beats, to, @unit)
        assert LivenessBeat.gaps_between(@from, to, 1_000) == old
        assert LivenessBeat.gaps_between(@from, to, 3) == Enum.take(old, 3)
      end
    end

    test "a window with no mark has none counted and no gap" do
      assert LivenessBeat.count_between(@from, DateTime.add(@from, 3600, :second)) == 0
      assert LivenessBeat.gaps_between(@from, DateTime.add(@from, 3600, :second), 3) == []
    end

    test "equal gaps are given in the order of time, as the stable sort of the old reading gave them" do
      seed_marks(@from, 100, [{50, 100}, {200, 250}, {300, 350}])
      to = DateTime.add(@from, 100 * 5 * 60, :second)

      old = old_gaps(old_marks(@from, to), to, @unit)

      assert Enum.map(LivenessBeat.gaps_between(@from, to, 10), & &1.from) ==
               Enum.map(old, & &1.from)
    end
  end

  describe "how long the runs given to an executor waited" do
    # The old reading: a queued and a claimed time for every run claimed in the window, reduced in Elixir.
    defp old_waits(from, to) do
      waits =
        Repo.all(
          from w in Workload,
            where: not is_nil(w.claimed_at) and w.claimed_at >= ^from and w.claimed_at < ^to,
            select: {w.inserted_at, w.claimed_at}
        )
        |> Enum.map(fn {queued, claimed} ->
          max(DateTime.diff(claimed, queued, :microsecond) / 1.0e6, 0.0)
        end)

      %{count: length(waits), mean_seconds: ControlPlane.Stats.mean(waits)}
    end

    defp claimed!(queued_at, wait_seconds) do
      id = Ecto.UUID.generate()
      {:ok, _} = Workloads.create(Fixtures.workload(id))

      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [
          inserted_at: queued_at,
          claimed_at: DateTime.add(queued_at, wait_seconds, :millisecond)
        ]
      )
    end

    test "the count and the mean are those of the old reading, with a wait of nothing and one that is negative" do
      from = ~U[2026-11-10 00:00:00.000000Z]
      to = ~U[2026-11-11 00:00:00.000000Z]

      for {hour, wait_ms} <- [{1, 1_500}, {3, 61_250}, {5, 0}, {7, -4_000}, {9, 3_600_999}] do
        claimed!(DateTime.add(from, hour * 3600, :second), wait_ms)
      end

      # Claimed outside the window, and never claimed: neither counts.
      claimed!(DateTime.add(from, -7200, :second), 1_000)
      claimed!(DateTime.add(to, 7200, :second), 1_000)
      {:ok, _} = Workloads.create(Fixtures.workload(Ecto.UUID.generate()))

      old = old_waits(from, to)
      assert old.count == 5

      new = Workloads.wait_between(from, to)
      assert new.count == old.count
      assert_in_delta new.mean_seconds, old.mean_seconds, 1.0e-6
    end

    test "a window in which nothing was claimed has none counted and no mean" do
      from = ~U[2026-11-10 00:00:00.000000Z]
      to = ~U[2026-11-11 00:00:00.000000Z]

      assert Workloads.wait_between(from, to) == %{count: 0, mean_seconds: nil}
      assert old_waits(from, to) == %{count: 0, mean_seconds: nil}
    end
  end
end
