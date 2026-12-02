defmodule ControlPlane.GitHubApp do
  @moduledoc """
  What it takes to act as a GitHub App: a token for the repository. There are two Apps, each
  named by the settings it reads (`:review_app`, which approves, and `:control_app`, which the
  control plane acts as), and nothing here is particular to either.

  An App has a private key in a file the operator names, or held in a variable itself where the
  platform keeps secrets as variables, and an id. The variable wins when both are set. The key
  signs a short-lived assertion that names the App; GitHub exchanges the assertion for a token
  that works on one repository for about an hour. The token is kept in memory until shortly
  before it ends and is handed to `gh` through its environment, so it is in no argument and no
  log. The key is read each time a token is needed, and nothing here ever repeats what was in it.

  `gh` cannot send the assertion (it sends a token's scheme, which GitHub refuses for it), so
  these few requests are made directly, over TLS with the system's roots.
  """

  @default_api "https://api.github.com"
  # An assertion may last ten minutes at most; this one lasts nine and is back-dated a
  # minute for a clock that is a little behind.
  @lasts 540
  @back_dated 60
  # A token is asked for again once it has less than this left.
  @margin 300
  @timeout 10_000

  @doc "Whether an approval can be submitted at all: the App and its key are both named."
  @spec enabled?(atom()) :: boolean()
  def enabled?(app) do
    present?(settings(app)[:app_id]) and
      (present?(settings(app)[:key]) or present?(settings(app)[:key_file]))
  end

  @doc """
  A token for this repository, and the login the App's reviews carry, or why there is none.
  `:disabled` when the App is not configured.
  """
  @spec token(atom(), String.t()) ::
          {:ok, %{token: String.t(), login: String.t()}} | {:error, String.t()} | :disabled
  def token(app, repository) do
    cond do
      is_function(settings(app)[:token], 1) -> settings(app)[:token].(repository)
      not enabled?(app) -> :disabled
      true -> cached(app, repository)
    end
  end

  @doc "Forget every kept token."
  @spec forget() :: :ok
  def forget do
    for {{__MODULE__, _, _} = key, _} <- :persistent_term.get(), do: :persistent_term.erase(key)
    :ok
  end

  @doc "The signed assertion that names the App, valid from `now` (seconds)."
  @spec assertion(atom(), integer()) :: {:ok, String.t()} | {:error, String.t()}
  def assertion(app, now \\ System.os_time(:second)) do
    with {:ok, key} <- read_key(app) do
      header = encode(%{"alg" => "RS256", "typ" => "JWT"})

      claims =
        encode(%{
          "iat" => now - @back_dated,
          "exp" => now + @lasts,
          "iss" => to_string(settings(app)[:app_id])
        })

      signature =
        (header <> "." <> claims)
        |> :public_key.sign(:sha256, key)
        |> Base.url_encode64(padding: false)

      {:ok, header <> "." <> claims <> "." <> signature}
    end
  end

  defp cached(app, repository) do
    key = {__MODULE__, app, repository}
    now = System.os_time(:second)

    case :persistent_term.get(key, nil) do
      %{expires_at: expires} = kept when expires - now > @margin ->
        {:ok, Map.take(kept, [:token, :login])}

      _ ->
        with {:ok, fresh} <- mint(app, repository) do
          :persistent_term.put(key, fresh)
          {:ok, Map.take(fresh, [:token, :login])}
        end
    end
  end

  defp mint(app, repository) do
    with {:ok, jwt} <- assertion(app),
         {:ok, %{"slug" => slug}} <- request(app, :get, "/app", jwt, nil, "the App"),
         {:ok, %{"id" => installation}} <-
           request(
             app,
             :get,
             "/repos/#{repository}/installation",
             jwt,
             nil,
             "the App's installation",
             "the GitHub App is not installed on #{repository}"
           ),
         {:ok, %{"token" => token, "expires_at" => expires_at}} <-
           request(
             app,
             :post,
             "/app/installations/#{installation}/access_tokens",
             jwt,
             %{"repositories" => [repository |> String.split("/") |> List.last()]},
             "a token for the installation"
           ),
         {:ok, expires, _} <- DateTime.from_iso8601(expires_at) do
      {:ok, %{token: token, login: slug <> "[bot]", expires_at: DateTime.to_unix(expires)}}
    else
      {:error, _} = error -> error
      _ -> {:error, "GitHub did not give a token in the shape expected"}
    end
  end

  defp request(app, method, path, jwt, body, what, not_found \\ nil) do
    url = String.to_charlist((settings(app)[:api_url] || @default_api) <> path)

    headers = [
      {~c"authorization", String.to_charlist("Bearer " <> jwt)},
      {~c"accept", ~c"application/vnd.github+json"},
      {~c"user-agent", ~c"hephaestium-control-plane"}
    ]

    request =
      if method == :get,
        do: {url, headers},
        else: {url, headers, ~c"application/json", Jason.encode!(body)}

    case :httpc.request(method, request, http_options(url), body_format: :binary) do
      {:ok, {{_, status, _}, _, answer}} when status in 200..299 ->
        case Jason.decode(answer) do
          {:ok, decoded} -> {:ok, decoded}
          _ -> {:error, "GitHub's answer for #{what} was not JSON"}
        end

      {:ok, {{_, 404, _}, _, _}} when is_binary(not_found) ->
        {:error, not_found <> " (no installation found, HTTP 404)"}

      {:ok, {{_, status, _}, _, _}} ->
        {:error, "GitHub refused #{what} (HTTP #{status})"}

      {:error, reason} ->
        {:error, "could not ask GitHub for #{what}: #{inspect_reason(reason)}"}
    end
  end

  defp http_options(url) do
    base = [timeout: @timeout, connect_timeout: @timeout]

    if List.starts_with?(url, ~c"https") do
      [
        ssl: [
          verify: :verify_peer,
          cacerts: :public_key.cacerts_get(),
          customize_hostname_check: [
            match_fun: :public_key.pkix_verify_hostname_match_fun(:https)
          ]
        ]
      ] ++ base
    else
      base
    end
  end

  # What went wrong, without anything that was sent.
  defp inspect_reason({:failed_connect, _}), do: "the connection failed"
  defp inspect_reason(:timeout), do: "it timed out"
  defp inspect_reason(_), do: "the request failed"

  defp read_key(app) do
    if present?(settings(app)[:key]) do
      parse_key(settings(app)[:key], "the #{named(app)}'s key in its environment variable")
    else
      read_key_file(app, settings(app)[:key_file])
    end
  end

  defp named(:control_app), do: "control App"
  defp named(_), do: "review App"

  defp read_key_file(app, file) do
    case File.read(file) do
      {:ok, pem} ->
        parse_key(pem, "the file #{file}")

      {:error, reason} ->
        {:error, "the #{named(app)}'s key file #{file} could not be read (#{reason})"}
    end
  end

  # What was read is never repeated, only where it came from.
  defp parse_key(pem, source) do
    with [entry | _] <- :public_key.pem_decode(pem),
         key when is_tuple(key) <- decode(entry) do
      {:ok, key}
    else
      _ -> {:error, "#{source} does not hold a private key an App can sign with"}
    end
  end

  defp decode(entry) do
    :public_key.pem_entry_decode(entry)
  rescue
    _ -> nil
  end

  defp encode(map), do: map |> Jason.encode!() |> Base.url_encode64(padding: false)

  defp present?(value), do: is_binary(value) and value != ""

  defp settings(app), do: Application.get_env(:control_plane, app) || []
end
