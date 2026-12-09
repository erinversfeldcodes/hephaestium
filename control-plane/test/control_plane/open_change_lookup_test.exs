defmodule ControlPlane.OpenChangeLookupTest do
  @moduledoc """
  What the GitHub adapter does when asked to open a pull request for a branch: it looks the
  branch's pull request up in every state first, and opens one only when the branch has none. Run
  against the `gh` stand-in, so it proves the adapter's logic against the shapes GitHub gives, not
  that GitHub answers so.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.{GitHub, StandInGitHub}

  @repo "erinversfeldcodes/gazebolang"
  @branch "heph/ticket-12"
  @list "repos/#{@repo}/pulls?state=all&head=erinversfeldcodes:#{@branch}&sort=created&direction=desc&per_page=100"
  @create "repos/#{@repo}/pulls"

  setup do
    gh = StandInGitHub.install_for_test("lookup", [@repo])

    StandInGitHub.respond_write(gh, "POST", @create, %{
      "html_url" => "https://github.com/#{@repo}/pull/99",
      "number" => 99
    })

    %{gh: gh}
  end

  defp pull(number, state, merged \\ false),
    do: %{
      "html_url" => "https://github.com/#{@repo}/pull/#{number}",
      "number" => number,
      "state" => state,
      "merged_at" => if(merged, do: "2026-01-01T00:00:00Z")
    }

  defp open_change, do: GitHub.CodeHost.open_change(@repo, @branch, "main", "t", "b")
  defp created(gh), do: Enum.filter(StandInGitHub.writes(gh), &(elem(&1, 1) == @create))

  test "an open pull request for the branch is the answer, and none is opened", %{gh: gh} do
    StandInGitHub.respond(gh, @list, [pull(7, "open")])

    assert {:ok, %{number: 7, url: "https://github.com/" <> _}} = open_change()
    assert created(gh) == []
  end

  test "a merged pull request for the branch is the answer, and none is opened", %{gh: gh} do
    StandInGitHub.respond(gh, @list, [pull(8, "closed", true)])

    assert {:ok, %{number: 8}} = open_change()
    assert created(gh) == []
  end

  test "a closed pull request for the branch is the answer, and none is opened", %{gh: gh} do
    StandInGitHub.respond(gh, @list, [pull(9, "closed")])

    assert {:ok, %{number: 9}} = open_change()
    assert created(gh) == []
  end

  test "of several, an open one is chosen over newer closed ones", %{gh: gh} do
    StandInGitHub.respond(gh, @list, [
      pull(12, "closed", true),
      pull(11, "open"),
      pull(10, "closed")
    ])

    assert {:ok, %{number: 11}} = open_change()
  end

  test "of several that are all ended, the most recently made is chosen", %{gh: gh} do
    # GitHub lists newest first, as the request asks.
    StandInGitHub.respond(gh, @list, [pull(12, "closed"), pull(11, "closed", true)])

    assert {:ok, %{number: 12}} = open_change()
  end

  test "a branch with no pull request in any state has one opened", %{gh: gh} do
    StandInGitHub.respond(gh, @list, [])

    assert {:ok, %{number: 99}} = open_change()
    assert [{"POST", @create, _}] = created(gh)
  end

  test "a lookup that fails is an error, and nothing is opened", %{gh: gh} do
    StandInGitHub.fail(gh, @list, "gh: Bad Gateway (HTTP 502)")

    assert {:error, message} = open_change()
    assert message =~ "502"
    assert created(gh) == []
  end
end
