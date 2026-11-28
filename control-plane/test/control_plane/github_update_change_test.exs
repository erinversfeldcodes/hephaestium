defmodule ControlPlane.GitHubUpdateChangeTest do
  @moduledoc """
  How `GitHub.CodeHost.update_change/3` reads GitHub's answers to `update-branch`. The messages
  are the ones GitHub documents for that endpoint (a 422 saying the expected head sha did not
  match, a 422 saying there is a merge conflict); that the live API words them so is from its
  documentation and is not proved here. `gh` is the stand-in, so what is shown is the mapping.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.{GitHub, StandInGitHub}

  @repo "erinversfeldcodes/gazebolang"
  @update "repos/#{@repo}/pulls/52/update-branch"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-update-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [@repo])

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      File.rm_rf(dir)
    end)

    %{gh: gh}
  end

  test "a 202 is an update made, sent with the head it expects", %{gh: gh} do
    StandInGitHub.respond_write(gh, "PUT", @update, %{
      "message" => "Updating pull request branch."
    })

    assert :ok = GitHub.CodeHost.update_change(@repo, 52, @sha)
    assert [{"PUT", @update, ["expected_head_sha=" <> @sha]}] = StandInGitHub.writes(gh)
  end

  test "the head having moved is stale, not an error", %{gh: gh} do
    StandInGitHub.fail_write(
      gh,
      "PUT",
      @update,
      "gh: Expected head sha didn’t match current head ref. (HTTP 422)"
    )

    assert :stale = GitHub.CodeHost.update_change(@repo, 52, @sha)
  end

  test "a merge conflict is a conflict", %{gh: gh} do
    StandInGitHub.fail_write(
      gh,
      "PUT",
      @update,
      "gh: merge conflict between base and head (HTTP 422)"
    )

    assert {:conflict, _} = GitHub.CodeHost.update_change(@repo, 52, @sha)
  end

  test "any other failure is an error, to be tried again", %{gh: gh} do
    StandInGitHub.fail_write(gh, "PUT", @update, "gh: Server Error (HTTP 502)")
    assert {:error, _} = GitHub.CodeHost.update_change(@repo, 52, @sha)

    StandInGitHub.fail_write(gh, "PUT", @update, "gh: Validation Failed (HTTP 422)")
    assert {:error, _} = GitHub.CodeHost.update_change(@repo, 52, @sha)
  end
end
