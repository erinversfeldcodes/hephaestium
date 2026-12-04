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
    dir = Path.join(System.tmp_dir!(), "cp-branch-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [@repo])

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
    end)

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

  test "a name that could be read as anything but a branch is refused before GitHub is asked", %{
    gh: gh
  } do
    for name <- ["", "-x", "../main", "a b", "epic/7;rm"] do
      assert {:error, _} = GitHub.CodeHost.ensure_branch(@repo, name)
    end

    assert StandInGitHub.writes(gh) == []
  end
end
