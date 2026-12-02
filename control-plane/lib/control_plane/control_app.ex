defmodule ControlPlane.ControlApp do
  @moduledoc """
  The GitHub App the control plane acts as: what it comments, labels, opens and closes on
  GitHub it does with a token of the App's installation on the repository concerned, not as a
  person. Its settings are `HEPH_APP_ID` and its key (`HEPH_APP_KEY` or `HEPH_APP_KEY_FILE`).
  Without them nothing here is used, and `gh` acts with the credential it holds, which is how a
  laptop runs. The review App only approves and is `ControlPlane.ReviewApp`.
  """

  alias ControlPlane.GitHubApp

  @app :control_app

  @doc "Whether the control plane acts as an App: it and its key are both named."
  @spec enabled?() :: boolean()
  def enabled?, do: GitHubApp.enabled?(@app)

  @doc "A token for this repository, or why there is none; `:disabled` with no App configured."
  @spec token(String.t()) ::
          {:ok, %{token: String.t(), login: String.t()}} | {:error, String.t()} | :disabled
  def token(repository), do: GitHubApp.token(@app, repository)

  @doc "Forget every kept token."
  @spec forget() :: :ok
  def forget, do: GitHubApp.forget()
end
