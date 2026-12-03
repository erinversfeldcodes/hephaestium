defmodule ControlPlane.ReadyRemovals do
  @moduledoc """
  Which removals of the ready label were the control plane's own. It takes the label off as it
  starts a run, with the approver's login, so the delivery that says the label came off does not
  say who did it. Each removal is noted before it is made and taken when its delivery is heard.

  A person can only take the label off after adding it again, and an approval makes a new run
  on most paths, which forgets any note whose delivery never came. A note older than
  `@fresh_seconds` is not heard for one, so a removal that was never delivered cannot swallow a
  person's later one.
  """

  import Ecto.Query

  alias ControlPlane.Repo

  alias ControlPlane.ReadyRemoval
  @fresh_seconds 600

  @doc "Note that the label is about to be taken off."
  @spec expect(String.t(), integer()) :: :ok
  def expect(repository, number) do
    Repo.insert_all(ReadyRemoval, [%{repository: repository, ticket_number: number}],
      on_conflict: :nothing
    )

    :ok
  end

  @doc "Whether the removal being heard is the control plane's. Nothing is spent by asking."
  @spec own?(String.t(), integer()) :: boolean()
  def own?(repository, number), do: Repo.exists?(fresh(repository, number))

  @doc """
  Spend the note once the delivery has been handled, so that a delivery handled again after a
  failure still finds it. Whether there was one.
  """
  @spec take?(String.t(), integer()) :: boolean()
  def take?(repository, number) do
    {count, _} = Repo.delete_all(note(repository, number))
    count > 0
  end

  defp fresh(repository, number) do
    since = DateTime.add(DateTime.utc_now(), -@fresh_seconds, :second)
    from(n in note(repository, number), where: n.noted_at >= ^since)
  end

  @doc "Forget any note: the removal was not made, or the ticket has since been approved again."
  @spec forget(String.t(), integer()) :: :ok
  def forget(repository, number) do
    Repo.delete_all(note(repository, number))
    :ok
  end

  defp note(repository, number),
    do: from(n in ReadyRemoval, where: n.repository == ^repository and n.ticket_number == ^number)
end
