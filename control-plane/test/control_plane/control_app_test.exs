defmodule ControlPlane.ControlAppTest do
  @moduledoc """
  The control plane acts on GitHub as its own App, with a short-lived installation token for the
  repository it is working on, not as a person. The token is minted for each installation,
  kept until shortly before it ends and asked for again after, and a repository the App is not
  installed on is refused with a reason. The HTTP exchange is proven against a local server that
  answers in the shapes GitHub gives; it does not prove that GitHub accepts this particular key.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.StandInAppServer

  @repo "erinversfeldcodes/gazebolang"

  setup do
    keys = StandInAppServer.keypair("cp-control-app")

    previous = Application.get_env(:control_plane, :control_app)
    ControlPlane.GitHubApp.forget()

    on_exit(fn ->
      Application.put_env(:control_plane, :control_app, previous)
      ControlPlane.GitHubApp.forget()
      File.rm_rf(keys.dir)
    end)

    Map.take(keys, [:path, :public, :pem])
  end

  defp configure(settings), do: Application.put_env(:control_plane, :control_app, settings)

  defp answers(token \\ "ghs_a_token", expires \\ 3_600),
    do: StandInAppServer.answers("hephaestium-cp", @repo, token, expires)

  @other "erinversfeldcodes/hephaestium"

  describe "the installation token" do
    test "is minted for each repository's own installation", %{path: path} do
      url =
        StandInAppServer.serve(
          Map.merge(answers("ghs_one"), %{
            {"GET", "/repos/#{@other}/installation"} => {200, ~s({"id":999})},
            {"POST", "/app/installations/999/access_tokens"} =>
              {201,
               Jason.encode!(%{
                 "token" => "ghs_two",
                 "expires_at" => DateTime.utc_now() |> DateTime.add(3600) |> DateTime.to_iso8601()
               })}
          })
        )

      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:ok, %{token: "ghs_one", login: "hephaestium-cp[bot]"}} =
               ControlPlane.GitHubApp.token(:control_app, @repo)

      assert {:ok, %{token: "ghs_two"}} = ControlPlane.GitHubApp.token(:control_app, @other)
    end

    test "is kept until shortly before it ends, and not asked for again", %{path: path} do
      url = StandInAppServer.serve(answers())
      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:ok, first} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert length(StandInAppServer.asked()) == 3
      assert {:ok, ^first} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert StandInAppServer.asked() == []
    end

    test "is asked for again once it is close to ending", %{path: path} do
      url = StandInAppServer.serve(answers("ghs_short", 30))
      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:ok, %{token: "ghs_short"}} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert length(StandInAppServer.asked()) == 3
      assert {:ok, %{token: "ghs_short"}} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert length(StandInAppServer.asked()) == 3, "a token with so little left was not reused"
    end

    test "a repository the App is not installed on is refused, saying so", %{path: path} do
      url =
        StandInAppServer.serve(%{
          {"GET", "/app"} => {200, ~s({"slug":"hephaestium-cp"})},
          {"GET", "/repos/#{@repo}/installation"} => {404, ~s({"message":"Not Found"})}
        })

      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:error, message} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert message =~ "not installed on #{@repo}"
    end

    test "is not enabled when it is not configured" do
      Application.delete_env(:control_plane, :control_app)

      refute ControlPlane.GitHubApp.enabled?(:control_app)
      assert ControlPlane.GitHubApp.token(:control_app, @repo) == :disabled
    end

    test "is not the review App: each has its own settings and its own tokens", %{path: path} do
      url = StandInAppServer.serve(answers("ghs_control"))
      configure(app_id: "1", key_file: path, api_url: url)

      Application.put_env(:control_plane, :review_app,
        app_id: "2",
        key_file: path,
        api_url: "http://127.0.0.1:1"
      )

      on_exit(fn -> Application.delete_env(:control_plane, :review_app) end)

      assert {:ok, %{token: "ghs_control"}} = ControlPlane.GitHubApp.token(:control_app, @repo)
      assert {:error, _} = ControlPlane.GitHubApp.token(:review_app, @repo)
    end
  end
end
