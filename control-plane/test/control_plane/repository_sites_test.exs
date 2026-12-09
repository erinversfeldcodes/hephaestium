defmodule ControlPlane.RepositorySitesTest do
  @moduledoc """
  Each place that splits a repository into its owner and name refuses what the shared parser
  refuses, with an error that says what was refused, and never runs `gh` or asks GitHub for it.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.{GitHub, GitHubApp, StandInGitHub}

  @bad ["nope", "a/b/c", "-a/b", "a_b/c", "a/..", "a/b.git", "a/b c", ""]

  setup do
    gh = StandInGitHub.install_for_test("sites", ["a/b"])
    on_exit(fn -> Application.delete_env(:control_plane, :control_app) end)
    %{dir: gh.dir}
  end

  test "reading a ticket's edits of a repository that is not owner/name is an error", %{dir: dir} do
    for bad <- @bad do
      assert {:error, message} = GitHub.Tracker.ticket_edits(bad, 1)
      assert message =~ "owner/name", "#{inspect(bad)}: #{message}"
      assert message =~ inspect(bad)
    end

    refute File.exists?(Path.join(dir, "gh-calls.log"))
  end

  test "opening a pull request in a repository that is not owner/name is an error", %{dir: dir} do
    for bad <- @bad do
      assert {:error, message} = GitHub.CodeHost.open_change(bad, "head", "main", "t", "b")
      assert message =~ "owner/name", "#{inspect(bad)}: #{message}"
      assert message =~ inspect(bad)
    end

    refute File.exists?(Path.join(dir, "gh-calls.log"))
  end

  test "a token for a repository that is not owner/name is refused before the key is read" do
    Application.put_env(:control_plane, :control_app, app_id: "1", key: "not a key")

    for bad <- @bad do
      assert {:error, message} = GitHubApp.token(:control_app, bad)
      assert message =~ "owner/name", "#{inspect(bad)}: #{message}"
    end
  end
end
