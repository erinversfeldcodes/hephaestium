defmodule ControlPlane.Config do
  @moduledoc """
  The one reader of the settings the control plane is configured with. A setting group (`:settle`,
  `:intake`, `:slo` and the rest) is a keyword list in the application environment that may be
  absent, and a setting in it may be absent or nil; a caller asks here for a setting with what it
  is when it is not set, and never reads the environment itself.
  """

  @app :control_plane

  @doc "The settings of a group, none where it is not set."
  @spec group(atom()) :: keyword()
  def group(name), do: Application.get_env(@app, name) || []

  @doc "One setting of a group, or `default` where it is not set."
  @spec get(atom(), atom(), term()) :: term()
  def get(group, key, default \\ nil), do: group(group)[key] || default

  @doc "A setting of a group that names a list (of repositories, for one), empty where it is not set."
  @spec list(atom(), atom()) :: list()
  def list(group, key), do: get(group, key, [])

  @doc "The Athenaeum release the skills and lenses are read from, where one is named."
  @spec athenaeum_ref() :: {:ok, String.t()} | :error
  def athenaeum_ref do
    case get(:settle, :athenaeum_ref) do
      ref when is_binary(ref) and ref != "" -> {:ok, ref}
      _ -> :error
    end
  end
end
