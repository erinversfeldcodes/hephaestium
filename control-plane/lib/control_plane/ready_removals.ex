defmodule ControlPlane.ReadyRemovals do
  @moduledoc """
  Which removals of the ready label were the control plane's own. It takes the label off as it
  starts a run, with the approver's login, so the delivery that says the label came off does not
  say who did it. Each removal is noted before it is made and taken when its delivery is heard.

  A person can only take the label off after adding it again, and an approval makes a new run,
  which forgets any note whose delivery never came.
  """

  import Ecto.Query

  alias ControlPlane.Repo

  @table "ready_removals"

  @doc "Note that the label is about to be taken off."
  @spec expect(String.t(), integer()) :: :ok
  def expect(repository, number) do
    Repo.insert_all(@table, [%{repository: repository, ticket_number: number}],
      on_conflict: :nothing
    )

    :ok
  end

  @doc "Whether the removal just heard is the control plane's, which it then is only once."
  @spec take?(String.t(), integer()) :: boolean()
  def take?(repository, number) do
    {count, _} = Repo.delete_all(note(repository, number))
    count > 0
  end

  @doc "Forget any note: the removal was not made, or the ticket has since been approved again."
  @spec forget(String.t(), integer()) :: :ok
  def forget(repository, number) do
    Repo.delete_all(note(repository, number))
    :ok
  end

  defp note(repository, number),
    do: from(n in @table, where: n.repository == ^repository and n.ticket_number == ^number)
end
