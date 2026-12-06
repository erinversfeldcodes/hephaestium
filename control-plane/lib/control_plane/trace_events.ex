defmodule ControlPlane.TraceEvents do
  @moduledoc """
  What happened to a ticket or its pull request that no other record keeps, so that the ticket's
  trace can show it: a webhook that named it, a settle pass that found something, and a change in
  how its checks stood.

  An event is kept only when it says something the last one of its kind for the same ticket or
  pull request did not: a delivery repeated, a pass that finds what the last found, and a check
  that is still in the state it was in leave no new row. Noting never fails what noted: a trace
  is for a person reading, and what it was written beside must not depend on it.
  """

  use Ecto.Schema

  import Ecto.Query

  require Logger

  alias ControlPlane.Repo

  @primary_key {:id, :binary_id, autogenerate: true}
  schema "trace_events" do
    field :repository, :string
    field :subject, :string
    field :number, :integer
    field :kind, :string
    field :detail, :map, default: %{}
    field :at, :utc_datetime_usec
  end

  @subjects ~w(ticket pull_request)a

  @doc "Keep an event of a ticket or a pull request, unless the last of its kind said the same."
  @spec note(String.t(), :ticket | :pull_request, integer() | String.t() | nil, String.t(), map()) ::
          :ok
  def note(repository, subject, number, kind, detail \\ %{})

  def note(_repository, _subject, nil, _kind, _detail), do: :ok

  def note(repository, subject, number, kind, detail) when subject in @subjects do
    number = to_integer(number)
    detail = Map.new(detail, fn {key, value} -> {to_string(key), value} end)
    subject = Atom.to_string(subject)

    last =
      Repo.one(
        from e in __MODULE__,
          where:
            e.repository == ^repository and e.subject == ^subject and e.number == ^number and
              e.kind == ^kind,
          order_by: [desc: e.at, desc: e.id],
          limit: 1,
          select: e.detail
      )

    if last != detail do
      Repo.insert!(%__MODULE__{
        repository: repository,
        subject: subject,
        number: number,
        kind: kind,
        detail: detail,
        at: DateTime.utc_now()
      })
    end

    :ok
  rescue
    exception ->
      Logger.warning(
        "could not note a #{kind} event of #{repository}: #{Exception.message(exception)}"
      )

      :ok
  end

  @doc "The events of a ticket and of the pull requests it opened, oldest first."
  @spec of_ticket(String.t(), integer(), [integer()]) :: [%__MODULE__{}]
  def of_ticket(repository, number, pull_requests) do
    Repo.all(
      from e in __MODULE__,
        where:
          e.repository == ^repository and
            ((e.subject == "ticket" and e.number == ^number) or
               (e.subject == "pull_request" and e.number in ^pull_requests)),
        order_by: [e.at, e.id]
    )
  end

  @doc "Remove the events older than `before`."
  @spec prune(DateTime.t()) :: non_neg_integer()
  def prune(before) do
    {count, _} = Repo.delete_all(from e in __MODULE__, where: e.at < ^before)
    count
  end

  defp to_integer(number) when is_integer(number), do: number
  defp to_integer(number) when is_binary(number), do: String.to_integer(number)
end
