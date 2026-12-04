defmodule ControlPlane.SloNotice do
  @moduledoc """
  The claim to tell a person that a budget is burnt, once for each budget and window. A job that
  runs again, or two that run at once, raise the notice only if they can insert the row.
  """

  use Ecto.Schema

  import Ecto.Query

  alias ControlPlane.Repo

  @primary_key false
  schema "slo_notices" do
    field :indicator, :string, primary_key: true
    field :period, :integer, primary_key: true
    field :raised_at, :utc_datetime_usec
    field :ticket, :string
  end

  @doc "Claim the notice. `true` for the one caller that got it, `false` for any other."
  @spec claim(String.t(), integer()) :: boolean()
  def claim(indicator, period) do
    {count, _} =
      Repo.insert_all(
        __MODULE__,
        [%{indicator: indicator, period: period, raised_at: DateTime.utc_now()}],
        on_conflict: :nothing
      )

    count == 1
  end

  @doc "Give the claim up, because the notice could not be raised and is to be tried again."
  @spec release(String.t(), integer()) :: :ok
  def release(indicator, period) do
    Repo.delete_all(
      from n in __MODULE__, where: n.indicator == ^indicator and n.period == ^period
    )

    :ok
  end

  @doc "Say where the notice was raised."
  @spec raised(String.t(), integer(), String.t()) :: :ok
  def raised(indicator, period, ticket) do
    Repo.update_all(
      from(n in __MODULE__, where: n.indicator == ^indicator and n.period == ^period),
      set: [ticket: ticket]
    )

    :ok
  end
end
