defmodule ControlPlane.GitHubActsAsAppTest do
  @moduledoc """
  With the control App configured, what the control plane does on GitHub it does as the App,
  with the token of the installation on the repository it concerns, and not with the credential
  `gh` holds (#298). A repository the App is not installed on is refused before `gh` is run, and
  with no App configured nothing changes.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.{GitHub, StandInGitHub}

  @repo "erinversfeldcodes/gazebolang"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-acts-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [@repo])

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.delete_env(:control_plane, :control_app)
      File.rm_rf(dir)
    end)

    %{gh: gh, dir: dir}
  end

  defp acts_as(fun), do: Application.put_env(:control_plane, :control_app, token: fun)

  defp tokens(dir) do
    case File.read(Path.join(dir, "gh-tokens.log")) do
      {:ok, text} -> String.split(text, "\n", trim: true)
      _ -> []
    end
  end

  test "a read of a repository's endpoint is made with that repository's installation token",
       %{gh: gh, dir: dir} do
    StandInGitHub.respond(gh, "repos/#{@repo}/issues/12", %{"number" => 12})
    acts_as(fn repository -> {:ok, %{token: "token-for-" <> repository, login: "cp[bot]"}} end)

    assert {:ok, %{"number" => 12}} = GitHub.get("repos/#{@repo}/issues/12")

    assert tokens(dir) == ["GET repos/#{@repo}/issues/12 token-for-#{@repo}"]
  end

  test "a write is made as the App too", %{gh: gh, dir: dir} do
    acts_as(fn repository -> {:ok, %{token: "token-for-" <> repository, login: "cp[bot]"}} end)

    assert {:ok, _} = GitHub.write("POST", "repos/#{@repo}/issues/12/comments", ["body=hi"])

    assert tokens(dir) == ["POST repos/#{@repo}/issues/12/comments token-for-#{@repo}"]
    assert gh.dir == dir
  end

  test "a repository the App is not installed on is refused, with the reason, and gh is not run",
       %{dir: dir} do
    acts_as(fn repository -> {:error, "the GitHub App is not installed on #{repository}"} end)

    assert {:error, message} = GitHub.get("repos/#{@repo}/issues/12")

    assert message =~ "not installed on #{@repo}"
    assert File.exists?(Path.join(dir, "gh-calls.log")) == false
  end

  test "a read that names no repository is made with gh's own credential", %{gh: gh, dir: dir} do
    StandInGitHub.respond(gh, "user", %{"login" => "someone"})
    acts_as(fn repository -> {:ok, %{token: "token-for-" <> repository, login: "cp[bot]"}} end)

    assert {:ok, %{"login" => "someone"}} = GitHub.get("user")

    assert tokens(dir) == []
  end

  test "with no App configured, nothing is added to gh's environment", %{gh: gh, dir: dir} do
    StandInGitHub.respond(gh, "repos/#{@repo}/issues/12", %{"number" => 12})

    assert {:ok, _} = GitHub.get("repos/#{@repo}/issues/12")

    assert tokens(dir) == []
  end

  describe "the workload heph builds" do
    alias ControlPlane.Intake

    @approval %{login: "maint", text: "2026-11-18T07:00:00Z"}

    test "heph reads GitHub as the App, with the installation's token", %{gh: gh, dir: dir} do
      StandInGitHub.heph_prints(gh, ControlPlane.Fixtures.workload())
      acts_as(fn repository -> {:ok, %{token: "token-for-" <> repository, login: "cp[bot]"}} end)

      Intake.build(@repo, 12, @approval)

      assert File.read!(Path.join(dir, "heph-tokens.log")) == "token-for-#{@repo}\n"
    end

    test "a repository the App is not installed on is not built, and heph is not run", %{
      gh: gh,
      dir: dir
    } do
      StandInGitHub.heph_prints(gh, ControlPlane.Fixtures.workload())
      acts_as(fn repository -> {:error, "the GitHub App is not installed on #{repository}"} end)

      assert {:could_not_build, message} = Intake.build(@repo, 12, @approval)

      assert message =~ "not installed on #{@repo}"
      assert File.exists?(Path.join(dir, "heph-calls.log")) == false
    end

    test "with no App, heph is given nothing of its own", %{gh: gh, dir: dir} do
      StandInGitHub.heph_prints(gh, ControlPlane.Fixtures.workload())

      Intake.build(@repo, 12, @approval)

      assert File.exists?(Path.join(dir, "heph-tokens.log")) == false
    end
  end
end
