defmodule ControlPlane.ControlAppTest do
  @moduledoc """
  The control plane acts on GitHub as its own App, with a short-lived installation token for the
  repository it is working on, not as a person (#298). The token is minted for each installation,
  kept until shortly before it ends and asked for again after, and a repository the App is not
  installed on is refused with a reason. The HTTP exchange is proven against a local server that
  answers in the shapes GitHub gives; it does not prove that GitHub accepts this particular key.
  """

  use ExUnit.Case, async: false

  alias ControlPlane.ControlApp

  @repo "erinversfeldcodes/gazebolang"

  setup do
    key = :public_key.generate_key({:rsa, 2048, 65_537})
    dir = Path.join(System.tmp_dir!(), "cp-control-app-#{System.unique_integer([:positive])}")
    File.mkdir_p!(dir)
    path = Path.join(dir, "app.pem")
    pem = :public_key.pem_encode([:public_key.pem_entry_encode(:RSAPrivateKey, key)])
    File.write!(path, pem)

    previous = Application.get_env(:control_plane, :control_app)
    ControlApp.forget()

    on_exit(fn ->
      Application.put_env(:control_plane, :control_app, previous)
      ControlApp.forget()
      File.rm_rf(dir)
    end)

    {:RSAPrivateKey, _, modulus, exponent, _, _, _, _, _, _, _} = key
    %{path: path, public: {:RSAPublicKey, modulus, exponent}, pem: pem}
  end

  defp configure(settings), do: Application.put_env(:control_plane, :control_app, settings)

  # A local server that answers the three requests a token needs, and tells the test
  # what it was asked, one request per connection.
  defp serve(answers) do
    {:ok, listener} = :gen_tcp.listen(0, [:binary, active: false, reuseaddr: true])
    {:ok, port} = :inet.port(listener)
    test = self()

    spawn_link(fn -> accept(listener, test, answers) end)
    "http://127.0.0.1:#{port}"
  end

  defp accept(listener, test, answers) do
    case :gen_tcp.accept(listener, 5_000) do
      {:ok, socket} ->
        {:ok, request} = :gen_tcp.recv(socket, 0, 5_000)
        [head | _] = String.split(request, "\r\n\r\n", parts: 2)
        [line | headers] = String.split(head, "\r\n")
        [method, path | _] = String.split(line, " ")
        authorization = Enum.find_value(headers, &header(&1, "authorization"))
        send(test, {:asked, method, path, authorization})

        {status, body} = Map.get(answers, {method, path}, {404, ~s({"message":"Not Found"})})

        :gen_tcp.send(
          socket,
          "HTTP/1.1 #{status} X\r\ncontent-type: application/json\r\ncontent-length: #{byte_size(body)}\r\nconnection: close\r\n\r\n#{body}"
        )

        :gen_tcp.close(socket)
        accept(listener, test, answers)

      {:error, _} ->
        :ok
    end
  end

  defp header(line, name) do
    case String.split(line, ": ", parts: 2) do
      [key, value] -> if String.downcase(key) == name, do: value
      _ -> nil
    end
  end

  defp answers(token \\ "ghs_a_token", expires \\ 3_600) do
    expires_at =
      DateTime.utc_now()
      |> DateTime.add(expires)
      |> DateTime.truncate(:second)
      |> DateTime.to_iso8601()

    %{
      {"GET", "/app"} => {200, ~s({"slug":"hephaestium-cp"})},
      {"GET", "/repos/#{@repo}/installation"} => {200, ~s({"id":184350266})},
      {"POST", "/app/installations/184350266/access_tokens"} =>
        {201, Jason.encode!(%{"token" => token, "expires_at" => expires_at})}
    }
  end

  defp asked do
    receive do
      {:asked, method, path, authorization} -> [{method, path, authorization} | asked()]
    after
      50 -> []
    end
  end

  @other "erinversfeldcodes/hephaestium"

  describe "the installation token" do
    test "is minted for each repository's own installation", %{path: path} do
      url =
        serve(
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

      assert {:ok, %{token: "ghs_one", login: "hephaestium-cp[bot]"}} = ControlApp.token(@repo)
      assert {:ok, %{token: "ghs_two"}} = ControlApp.token(@other)
    end

    test "is kept until shortly before it ends, and not asked for again", %{path: path} do
      url = serve(answers())
      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:ok, first} = ControlApp.token(@repo)
      assert length(asked()) == 3
      assert {:ok, ^first} = ControlApp.token(@repo)
      assert asked() == []
    end

    test "is asked for again once it is close to ending", %{path: path} do
      url = serve(answers("ghs_short", 30))
      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:ok, %{token: "ghs_short"}} = ControlApp.token(@repo)
      assert length(asked()) == 3
      assert {:ok, %{token: "ghs_short"}} = ControlApp.token(@repo)
      assert length(asked()) == 3, "a token with so little left was not reused"
    end

    test "a repository the App is not installed on is refused, saying so", %{path: path} do
      url =
        serve(%{
          {"GET", "/app"} => {200, ~s({"slug":"hephaestium-cp"})},
          {"GET", "/repos/#{@repo}/installation"} => {404, ~s({"message":"Not Found"})}
        })

      configure(app_id: "5862313", key_file: path, api_url: url)

      assert {:error, message} = ControlApp.token(@repo)
      assert message =~ "not installed on #{@repo}"
    end

    test "is not enabled when it is not configured" do
      Application.delete_env(:control_plane, :control_app)

      refute ControlApp.enabled?()
      assert ControlApp.token(@repo) == :disabled
    end

    test "is not the review App: each has its own settings and its own tokens", %{path: path} do
      url = serve(answers("ghs_control"))
      configure(app_id: "1", key_file: path, api_url: url)

      Application.put_env(:control_plane, :review_app,
        app_id: "2",
        key_file: path,
        api_url: "http://127.0.0.1:1"
      )

      on_exit(fn -> Application.delete_env(:control_plane, :review_app) end)

      assert {:ok, %{token: "ghs_control"}} = ControlApp.token(@repo)
      assert {:error, _} = ControlPlane.ReviewApp.token(@repo)
    end
  end
end
