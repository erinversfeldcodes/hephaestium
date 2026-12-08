defmodule ControlPlane.LivenessBeat do
  @moduledoc """
  A mark that the control plane was running, one for each five minutes. Nothing else the control
  plane keeps says that it was up while no work was done, so the availability of the control plane
  is read from the marks that are missing.
  """

  use Ecto.Schema

  import Ecto.Query

  alias ControlPlane.Repo
  alias ControlPlane.Clock

  @seconds 300
  @keep_days 120

  @primary_key false
  schema "liveness_beats" do
    field :at, :utc_datetime_usec, primary_key: true
  end

  @doc "How many seconds one mark stands for."
  @spec seconds() :: pos_integer()
  def seconds, do: @seconds

  @doc "Mark the five minutes `now` falls in, and forget the marks older than any window is read over."
  @spec note(DateTime.t()) :: :ok
  def note(now \\ DateTime.utc_now()) do
    unix = DateTime.to_unix(now, :second)
    at = DateTime.from_unix!((unix - rem(unix, @seconds)) * 1_000_000, :microsecond)

    Repo.insert_all(__MODULE__, [%{at: at}], on_conflict: :nothing)
    Repo.delete_all(from b in __MODULE__, where: b.at < ^Clock.days_ago(now, @keep_days))
    :ok
  end

  @doc "The first mark there is, or nothing where none has been made."
  @spec first() :: DateTime.t() | nil
  def first, do: Repo.aggregate(__MODULE__, :min, :at)

  @doc "The marks in `[from, to)`, oldest first."
  @spec between(DateTime.t(), DateTime.t()) :: [DateTime.t()]
  def between(from, to) do
    Repo.all(
      from b in __MODULE__, where: b.at >= ^from and b.at < ^to, order_by: b.at, select: b.at
    )
  end
end
