defmodule ControlPlane.GitHubEnsureBranchTest do
  @moduledoc """
  How `GitHub.CodeHost.ensure_branch/2` makes an epic's integration branch: from the tip of the
  default branch when it is not there, and nothing at all when it is. `gh` is the stand-in, so
  what is shown is the mapping, not that GitHub words its answers so.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.{GitHub, StandInGitHub}

  @repo "erinversfeldcodes/gazebolang"
  @tip "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"

  setup do
    gh = StandInGitHub.install_for_test("branch", [@repo])

    StandInGitHub.respond(gh, "repos/#{@repo}", %{"default_branch" => "main"})

    StandInGitHub.respond(gh, "repos/#{@repo}/git/ref/heads/main", %{"object" => %{"sha" => @tip}})

    %{gh: gh}
  end

  test "a branch that is not there is made from the tip of the default branch", %{gh: gh} do
    assert {:ok, :created} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")

    assert [{"POST", "repos/#{@repo}/git/refs", fields}] = StandInGitHub.writes(gh)
    assert "ref=refs/heads/epic/7" in fields
    assert "sha=#{@tip}" in fields
  end

  test "a branch that is there is left as it is, and nothing is written", %{gh: gh} do
    StandInGitHub.respond(gh, "repos/#{@repo}/git/ref/heads/epic/7", %{
      "object" => %{"sha" => "0123456789abcdef0123456789abcdef01234567"}
    })

    assert {:ok, :exists} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
    assert StandInGitHub.writes(gh) == []
  end

  test "a failure to make it is an error, to be tried again", %{gh: gh} do
    StandInGitHub.fail_write(gh, "POST", "repos/#{@repo}/git/refs", "gh: Server Error (HTTP 502)")

    assert {:error, _} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
  end

  test "a read of the branch that fails for any reason but its not being there makes nothing",
       %{gh: gh} do
    StandInGitHub.fail(gh, "repos/#{@repo}/git/ref/heads/epic/7", "gh: Server Error (HTTP 502)")

    assert {:error, message} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
    assert message =~ "502"
    assert StandInGitHub.writes(gh) == [], "a branch that may be there is not made over"
  end

  test "a branch made by another caller between the read and the write is an error, and is there on the next try",
       %{gh: gh} do
    StandInGitHub.fail_write(
      gh,
      "POST",
      "repos/#{@repo}/git/refs",
      "gh: Reference already exists (HTTP 422)"
    )

    assert {:error, message} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
    assert message =~ "already exists"

    StandInGitHub.clear_write_failure(gh, "POST", "repos/#{@repo}/git/refs")

    StandInGitHub.respond(gh, "repos/#{@repo}/git/ref/heads/epic/7", %{
      "object" => %{"sha" => @tip}
    })

    assert {:ok, :exists} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
  end

  test "a default branch that cannot be read makes nothing, and says so", %{gh: gh} do
    StandInGitHub.fail(gh, "repos/#{@repo}", "gh: Server Error (HTTP 500)")

    assert {:error, message} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
    assert message =~ "500"
    assert StandInGitHub.writes(gh) == []
  end

  test "a repository that does not say its default branch makes nothing", %{gh: gh} do
    StandInGitHub.respond(gh, "repos/#{@repo}", %{"name" => "gazebolang"})

    assert {:error, message} = GitHub.CodeHost.ensure_branch(@repo, "epic/7")
    assert message =~ "default branch"
    assert StandInGitHub.writes(gh) == []
  end

  test "a name that could be read as anything but a branch is refused before GitHub is asked", %{
    gh: gh
  } do
    for name <- ["", "-x", "../main", "a b", "epic/7;rm"] do
      assert {:error, _} = GitHub.CodeHost.ensure_branch(@repo, name)
    end

    assert StandInGitHub.writes(gh) == []
  end
end
