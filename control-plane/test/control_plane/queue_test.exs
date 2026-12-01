defmodule ControlPlane.QueueTest do
  @moduledoc """
  The queue a person sees and moves. The list is the order a worker is given work in, and a
  move pins as little as gives the new order.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{DeviceTokens, Leases, Queue, Repo, Scheduling, Workload, Workloads}

  setup do
    {:ok, %{record: token}} = DeviceTokens.issue("erinversfeldcodes", "laptop")
    DeviceTokens.slots(token, 10)

    # Queued in this order, a minute apart, so that they are due in this order.
    [a, b, c, d] =
      for {number, minutes} <- [{1, 40}, {2, 30}, {3, 20}, {4, 10}] do
        document =
          workload()
          |> put_in(["approval", "approvedBy"], "erinversfeldcodes")
          |> put_in(["ticket", "number"], Integer.to_string(number))
          |> Map.put("id", Ecto.UUID.generate())

        {:ok, record} = Workloads.create(document)
        at = DateTime.add(DateTime.utc_now(), -minutes * 60, :second)

        Repo.update_all(from(w in Workload, where: w.id == ^record.id),
          set: [inserted_at: at, due_at: Scheduling.due(at, "implementation", 0, 0)]
        )

        record.id
      end

    %{token: token, a: a, b: b, c: c, d: d}
  end

  defp order, do: Enum.map(Queue.list(), & &1.id)
  defp pins, do: Repo.all(from w in Workload, where: not is_nil(w.pin_position), select: w.id)
  defp made, do: Repo.all(from w in Workload, order_by: w.id, select: {w.id, w.inserted_at})

  test "the list is the order a worker is given the work in", %{token: token, a: a, c: c} do
    :ok = Queue.move(c, %{"to" => "top"}, "octocat")
    listed = order()
    assert hd(listed) == c

    given =
      for _ <- listed do
        {:ok, workload} = Leases.claim(Repo.get!(ControlPlane.DeviceToken, token.id))
        workload.id
      end

    assert given == listed
    assert Enum.at(given, 1) == a
  end

  test "each form of move gives the order asked for", %{a: a, b: b, c: c, d: d} do
    for {move, id, expected} <- [
          {%{"to" => "top"}, d, [d, a, b, c]},
          {%{"to" => "bottom"}, d, [a, b, c, d]},
          {%{"up" => 2}, d, [a, d, b, c]},
          {%{"down" => 1}, a, [d, a, b, c]},
          {%{"before" => b}, c, [d, a, c, b]},
          {%{"after" => b}, d, [a, c, b, d]}
        ] do
      assert :ok = Queue.move(id, move, "octocat")
      assert order() == expected, inspect(move)
    end
  end

  test "a move pins no more than gives the order, and changes no creation time",
       %{a: a, c: c} do
    before = made()

    :ok = Queue.move(c, %{"up" => 1}, "octocat")

    assert Enum.sort(pins()) == Enum.sort([a, c]), "what is above and the one moved"
    assert made() == before
  end

  test "who moved what, and from where to where, is kept", %{d: d} do
    :ok = Queue.move(d, %{"to" => "top"}, "octocat")

    assert [["octocat", 4, 1]] =
             Repo.query!("SELECT login, from_position, to_position FROM queue_moves").rows
  end

  test "a run that is not waiting cannot be moved, nor one that does not exist",
       %{token: token, a: a} do
    {:ok, %{id: ^a}} = Leases.claim(Repo.get!(ControlPlane.DeviceToken, token.id))

    assert Queue.move(a, %{"to" => "top"}, "octocat") == {:error, :not_waiting}
    assert Queue.move(Ecto.UUID.generate(), %{"to" => "top"}, "octocat") == {:error, :unknown}
    assert Queue.move(order() |> hd(), %{"sideways" => 1}, "octocat") == {:error, :bad_move}
  end

  test "what each run waits for is said", %{a: a} do
    Application.put_env(:control_plane, :schedule, multiplier: 0)
    on_exit(fn -> Application.put_env(:control_plane, :schedule, multiplier: 1_000) end)

    assert %{waits_for: "held at the limit: open 0/0"} = Enum.find(Queue.list(), &(&1.id == a))
  end
end
