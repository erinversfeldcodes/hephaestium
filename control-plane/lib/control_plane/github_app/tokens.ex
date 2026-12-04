defmodule ControlPlane.GitHubApp.Tokens do
  @moduledoc """
  The installation tokens an App has been given, kept until shortly before they end. A token
  changes every hour for each repository, so it is kept in a process of its own and not in
  `:persistent_term`, which every change to makes the whole VM look again.
  """

  use Agent

  def start_link(_options), do: Agent.start_link(fn -> %{} end, name: __MODULE__)

  @doc "The token kept for this App and repository, if one is."
  @spec get(atom(), String.t()) :: map() | nil
  def get(app, repository), do: Agent.get(__MODULE__, &Map.get(&1, {app, repository}))

  @doc "Keep a token."
  @spec put(atom(), String.t(), map()) :: :ok
  def put(app, repository, token),
    do: Agent.update(__MODULE__, &Map.put(&1, {app, repository}, token))

  @doc "Forget every token."
  @spec clear() :: :ok
  def clear, do: Agent.update(__MODULE__, fn _ -> %{} end)
end
