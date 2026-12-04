defmodule ControlPlane.StandInAppServer do
  @moduledoc """
  For the tests of an App's token: a key to sign with, and a local server that answers the three
  requests a token needs in the shapes GitHub gives, and tells the test what it was asked, one
  request per connection. It does not prove that GitHub accepts a particular key.
  """

  @doc "A fresh private key, written as a PEM file in a directory of its own."
  def keypair(name) do
    key = :public_key.generate_key({:rsa, 2048, 65_537})
    dir = Path.join(System.tmp_dir!(), "#{name}-#{System.unique_integer([:positive])}")
    File.mkdir_p!(dir)
    path = Path.join(dir, "app.pem")
    pem = :public_key.pem_encode([:public_key.pem_entry_encode(:RSAPrivateKey, key)])
    File.write!(path, pem)
    {:RSAPrivateKey, _, modulus, exponent, _, _, _, _, _, _, _} = key
    %{dir: dir, path: path, public: {:RSAPublicKey, modulus, exponent}, pem: pem}
  end

  @doc "Serve these answers, and send the calling test `{:asked, method, path, authorization}`."
  def serve(answers) do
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

  @doc "What an App's three requests answer: its name, its installation on the repository, a token."
  def answers(slug, repository, token \\ "ghs_a_token", expires \\ 3_600) do
    expires_at =
      DateTime.utc_now()
      |> DateTime.add(expires)
      |> DateTime.truncate(:second)
      |> DateTime.to_iso8601()

    %{
      {"GET", "/app"} => {200, ~s({"slug":"#{slug}"})},
      {"GET", "/repos/#{repository}/installation"} => {200, ~s({"id":184350266})},
      {"POST", "/app/installations/184350266/access_tokens"} =>
        {201, Jason.encode!(%{"token" => token, "expires_at" => expires_at})}
    }
  end

  @doc "Every request the server has been asked since the last look, once it has been quiet a moment."
  def asked do
    receive do
      {:asked, method, path, authorization} -> [{method, path, authorization} | asked()]
    after
      50 -> []
    end
  end
end
