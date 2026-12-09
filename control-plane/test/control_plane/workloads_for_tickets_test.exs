defmodule ControlPlane.WorkloadsForTicketsTest do
  @moduledoc """
  A query restricted to a list of tickets is restricted to exactly those tickets: the repository
  and the number together, not each on its own, which would return every repository's ticket 7
  when one repository's was asked for.
  """

  use ControlPlane.DataCase

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Workload, Workloads}

  defp made(repository, number) do
    [owner, name] = String.split(repository, "/")

    {:ok, created} =
      workload()
      |> put_in(["repository", "owner"], owner)
      |> put_in(["repository", "name"], name)
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Workloads.create()

    {created.repository, created.ticket_number}
  end

  defp found(tickets) do
    from(w in Workloads.for_tickets(Workload, tickets), select: {w.repository, w.ticket_number})
    |> Repo.all()
    |> Enum.sort()
  end

  test "the pair is matched, so a number of another repository, and another number of this one, are left out" do
    a7 = made("o/a", 7)
    a8 = made("o/a", 8)
    b7 = made("o/b", 7)
    b8 = made("o/b", 8)

    assert found([a7]) == [a7]
    assert found([a7, b8]) == Enum.sort([a7, b8])
    assert found([a8, b7]) == Enum.sort([a8, b7])
    assert found([a7, a8, b7, b8]) == Enum.sort([a7, a8, b7, b8])
  end

  test "no tickets are no workloads, and a ticket nothing was made for is not there" do
    made("o/a", 7)

    assert found([]) == []
    assert found([{"o/a", 9}]) == []
  end

  test "it narrows any query that has a repository and a ticket number, such as the spend ledger" do
    made("o/a", 7)

    assert Repo.all(Workloads.for_tickets(ControlPlane.SpendEntry, [{"o/a", 7}])) == []
  end
end
