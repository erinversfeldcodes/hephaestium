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

  @doc "How many marks there are in `[from, to)`."
  @spec count_between(DateTime.t(), DateTime.t()) :: non_neg_integer()
  def count_between(from, to),
    do: Repo.aggregate(from(b in __MODULE__, where: b.at >= ^from and b.at < ^to), :count)

  @doc """
  The longest stretches in `[from, to)` in which marks are missing, longest first and, where two
  are as long, the earlier first: at most `limit` of them, each as the time of the first mark
  missing and how many seconds were silent after the one mark a stretch is allowed. A stretch runs
  from one mark to the next, and from the last mark to `to`; the stretch before the first mark is
  not one. The database finds them, so the marks of a window are not read into memory.
  """
  @spec gaps_between(DateTime.t(), DateTime.t(), pos_integer()) :: [
          %{from: DateTime.t(), seconds: pos_integer()}
        ]
  def gaps_between(from, to, limit) do
    marks =
      from b in __MODULE__,
        where: b.at >= ^from and b.at < ^to,
        windows: [ordered: [order_by: b.at]],
        select: %{
          last: b.at,
          next:
            type(
              over(fragment("lead(?, 1, ?)", b.at, type(^to, :utc_datetime_usec)), :ordered),
              :utc_datetime_usec
            )
        }

    Repo.all(
      from m in subquery(marks),
        where:
          fragment("floor(extract(epoch from ? - ?))::bigint", m.next, m.last) > ^(2 * @seconds),
        order_by: [
          desc: fragment("floor(extract(epoch from ? - ?))::bigint", m.next, m.last),
          asc: m.last
        ],
        limit: ^limit,
        select: %{
          last: m.last,
          silent:
            type(fragment("floor(extract(epoch from ? - ?))::bigint", m.next, m.last), :integer)
        }
    )
    |> Enum.map(&%{from: DateTime.add(&1.last, @seconds, :second), seconds: &1.silent - @seconds})
  end
end
