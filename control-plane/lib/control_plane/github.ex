defmodule ControlPlane.GitHub do
  @moduledoc """
  Reading and changing GitHub by running `gh`. Everything the control plane does there goes
  through here. `gh` acts with the credential it holds, unless the control plane acts as its own
  App (`ControlPlane.ControlApp`): then each call about a repository is made with the token of
  the App's installation on that repository, handed to `gh` through its environment, and a
  repository the App is not installed on is refused with the reason before `gh` is run. A call
  that names no repository (the signed-in user, a search) is made with `gh`'s own credential.
  """

  alias ControlPlane.{ControlApp, Programs}

  @doc "The command that is run: `gh`, or what the configuration says."
  def command, do: Application.get_env(:control_plane, :intake, []) |> Keyword.get(:gh, "gh")

  @doc "Read one endpoint, as decoded JSON."
  @spec get(String.t()) :: {:ok, term()} | {:error, String.t()}
  def get(endpoint), do: run(["api", endpoint])

  @doc "Read an endpoint that answers with text, not JSON: a job's log."
  @spec text(String.t()) :: {:ok, String.t()} | {:error, String.t()}
  def text(endpoint) do
    with true <- Programs.allowed?(command()) || {:error, Programs.refusal(command())},
         {:ok, environment} <- acting_as(["api", endpoint], []) do
      case System.cmd(command(), ["api", "--allow-escape-sequences", endpoint],
             stderr_to_stdout: true,
             env: environment
           ) do
        {output, 0} -> {:ok, strip_escapes(output)}
        {output, _} -> {:error, String.trim(output)}
      end
    end
  rescue
    error in ErlangError -> {:error, "gh could not be run: #{inspect(error.original)}"}
  end

  # An Actions log holds colour and erase codes (`ESC[1m`, `ESC[0K`): CSI sequences, which are
  # noise in the excerpt the agent reads.
  defp strip_escapes(text), do: String.replace(text, ~r/\e\[[0-?]*[ -\/]*[@-~]/, "")

  @doc "Read a file's own text from the contents API, not the JSON that wraps it."
  @spec raw(String.t()) :: {:ok, String.t()} | {:error, String.t()}
  def raw(endpoint) do
    with true <- Programs.allowed?(command()) || {:error, Programs.refusal(command())},
         {:ok, environment} <- acting_as(["api", endpoint], []) do
      case System.cmd(
             command(),
             ["api", "-H", "Accept: application/vnd.github.raw+json", endpoint],
             stderr_to_stdout: true,
             env: environment
           ) do
        {output, 0} -> {:ok, output}
        {output, _} -> {:error, String.trim(output)}
      end
    end
  rescue
    error in ErlangError -> {:error, "gh could not be run: #{inspect(error.original)}"}
  end

  @doc "Read every page of a list endpoint, as one list."
  @spec get_all(String.t()) :: {:ok, [term()]} | {:error, String.t()}
  def get_all(endpoint) do
    with {:ok, pages} <- run(["api", endpoint, "--paginate", "--slurp"]) do
      {:ok, pages |> List.wrap() |> Enum.flat_map(&List.wrap/1)}
    end
  end

  @doc """
  Change something on GitHub: a label, a comment, an issue. `gh` makes the request with its
  own credentials, so what it may change is what its login may.
  """
  @spec write(String.t(), String.t(), [String.t() | {:typed, String.t()}], keyword()) ::
          {:ok, term()} | {:error, String.t()}
  def write(method, endpoint, fields, options \\ []) do
    run(["api", "-X", method, endpoint | Enum.flat_map(fields, &field/1)], options)
  end

  # A field is sent as text; one marked `:typed` is sent as what it looks like, a number
  # for a number, as the sub-issue and dependency endpoints ask for the id of an issue.
  defp field({:typed, value}), do: ["-F", value]
  defp field(value), do: ["-f", value]

  @doc "Run a GraphQL query with variables, as decoded JSON."
  @spec graphql(String.t(), keyword()) :: {:ok, term()} | {:error, String.t()}
  def graphql(query, variables) do
    flags =
      Enum.flat_map(variables, fn
        {name, value} when is_integer(value) -> ["-F", "#{name}=#{value}"]
        {name, value} -> ["-f", "#{name}=#{value}"]
      end)

    run(["api", "graphql", "-f", "query=#{query}" | flags])
  end

  # `token:` makes `gh` act as that token for this one request, through its environment
  # so that it is in no argument.
  defp run(arguments, options \\ []) do
    if Programs.allowed?(command()) do
      execute(arguments, options)
    else
      {:error, Programs.refusal(command())}
    end
  end

  defp execute(arguments, options) do
    with {:ok, environment} <- acting_as(arguments, options) do
      case System.cmd(command(), arguments, stderr_to_stdout: true, env: environment) do
        {output, 0} ->
          case Jason.decode(output) do
            {:ok, decoded} ->
              {:ok, decoded}

            {:error, _} ->
              {:error, "gh did not answer with JSON: #{String.slice(output, 0, 200)}"}
          end

        {output, _status} ->
          {:error, String.trim(output)}
      end
    end
  rescue
    error in ErlangError -> {:error, "gh could not be run: #{inspect(error.original)}"}
  end

  @doc """
  The environment a program that reads GitHub through `gh` (as `heph` does) is started with for
  this repository: the control App's installation token as `GH_TOKEN`, or nothing where no App is
  configured. A repository the App is not installed on is an error, with the reason.
  """
  @spec environment_for(String.t()) :: {:ok, [{String.t(), String.t()}]} | {:error, String.t()}
  def environment_for(repository), do: acting_as(["api", "repos/#{repository}"], [])

  # Whose credential `gh` acts with for these arguments: the one a caller gave, else the control
  # App's installation on the repository they name, else its own.
  defp acting_as(arguments, options) do
    case options[:token] do
      token when is_binary(token) ->
        {:ok, [{"GH_TOKEN", token}]}

      _ ->
        with repository when is_binary(repository) <- repository_of(arguments),
             true <- ControlApp.enabled?() or is_function(app_settings()[:token], 1) do
          case ControlApp.token(repository) do
            {:ok, %{token: token}} -> {:ok, [{"GH_TOKEN", token}]}
            {:error, message} -> {:error, message}
            :disabled -> {:ok, []}
          end
        else
          _ -> {:ok, []}
        end
    end
  end

  defp app_settings, do: Application.get_env(:control_plane, :control_app) || []

  # The repository an `api` call is about: from `repos/OWNER/NAME/...`, or, for GraphQL, from the
  # `owner` and `name` it is given.
  defp repository_of(arguments) do
    endpoint =
      Enum.find(arguments, &(is_binary(&1) and Regex.match?(~r{^/?repos/[^/]+/[^/?]+}, &1)))

    case endpoint && Regex.run(~r{^/?repos/([^/]+)/([^/?]+)}, endpoint) do
      [_, owner, name] -> owner <> "/" <> name
      _ -> graphql_repository(arguments)
    end
  end

  defp graphql_repository(arguments) do
    owner = Enum.find_value(arguments, &variable(&1, "owner"))
    name = Enum.find_value(arguments, &variable(&1, "name"))
    if owner && name, do: owner <> "/" <> name
  end

  defp variable(argument, name) do
    case is_binary(argument) && String.split(argument, "=", parts: 2) do
      [^name, value] -> value
      _ -> nil
    end
  end
end
