defmodule ControlPlane.SettleTicketsJobTest do
  @moduledoc """
  What the periodic pass does beside settling: it corrects double labels and, having got
  through, ends a hold the database's trouble began.
  """

  use ControlPlane.DataCase

  alias ControlPlane.{Backpressure, StandInGitHub}
  alias ControlPlane.Jobs.SettleTickets

  @repo "erinversfeldcodes/gazebolang"

  setup do
    gh = StandInGitHub.install_for_test("settle-job")
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [@repo])
    Backpressure.succeeded()

    on_exit(fn ->
      Backpressure.succeeded()
    end)

    %{gh: gh}
  end

  test "a pass looks for double labels and ends a hold", %{gh: gh} do
    Backpressure.failed(%DBConnection.ConnectionError{message: "none to be had"})
    assert Backpressure.wait_seconds() > 0

    assert :ok = SettleTickets.perform(%Oban.Job{args: %{}})

    assert File.read!(Path.join(gh.dir, "gh-calls.log")) =~ "labels=heph:"
    assert Backpressure.wait_seconds() == 0
  end
end
