defmodule ControlPlane.ReviewApp do
  @moduledoc """
  The GitHub App that approves a pull request when every lens that blocks has approved its head
  commit: its settings (`HEPH_REVIEW_APP_ID` and its key) and a token for the repository, which
  `ControlPlane.GitHubApp` makes. This App only approves; what the control plane does on GitHub
  is `ControlPlane.ControlApp`'s.
  """

  alias ControlPlane.GitHubApp

  @app :review_app

  @doc "Whether an approval can be submitted at all: the App and its key are both named."
  @spec enabled?() :: boolean()
  def enabled?, do: GitHubApp.enabled?(@app)

  @doc "A token for this repository, and the login the App's reviews carry, or why there is none."
  @spec token(String.t()) ::
          {:ok, %{token: String.t(), login: String.t()}} | {:error, String.t()} | :disabled
  def token(repository), do: GitHubApp.token(@app, repository)

  @doc "Forget every kept token."
  @spec forget() :: :ok
  def forget, do: GitHubApp.forget()

  @doc "The signed assertion that names the App, valid from `now` (seconds)."
  @spec assertion(integer()) :: {:ok, String.t()} | {:error, String.t()}
  def assertion(now \\ System.os_time(:second)), do: GitHubApp.assertion(@app, now)
end
