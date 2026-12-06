defmodule ControlPlane.NoticeClaim do
  @moduledoc """
  The claim to tell a person of something, once for each subject and period: a budget that is
  burnt (the subject is the budget's key), or an alert that is true (`alert:<key>`). A job that
  runs again, or two that run at once, raise the notice only if they can take the claim.

  A claim is taken before the ticket is made and gets the ticket's number when it is. A caller
  that dies between the two leaves a claim with no ticket, which would silence the notice for the
  whole period; so a claim that has had no ticket for `@stale_minutes` is taken over by the next
  caller, once.
  """

  use Ecto.Schema

  import Ecto.Query

  alias ControlPlane.Repo

  # Longer than a ticket takes to make, so a caller still at it is not taken over; short enough
  # that a notice lost to a crash is told by the next hourly pass and not the next period.
  @stale_minutes 10

  @primary_key false
  schema "notice_claims" do
    field :subject, :string, primary_key: true
    field :period, :integer, primary_key: true
    field :raised_at, :utc_datetime_usec
    field :ticket, :string
  end

  @doc "Claim the notice. `true` for the one caller that got it, `false` for any other."
  @spec claim(String.t(), integer(), DateTime.t()) :: boolean()
  def claim(subject, period, now \\ DateTime.utc_now()) do
    {count, _} =
      Repo.insert_all(
        __MODULE__,
        [%{subject: subject, period: period, raised_at: now}],
        on_conflict: :nothing
      )

    count == 1 or take_over(subject, period, now)
  end

  # A claim with no ticket that nobody has been making one for. Moving its time on is what makes
  # the take-over one caller's: a second finds the claim fresh.
  defp take_over(subject, period, now) do
    stale = DateTime.add(now, -@stale_minutes * 60, :second)

    {count, _} =
      Repo.update_all(
        from(n in __MODULE__,
          where:
            n.subject == ^subject and n.period == ^period and is_nil(n.ticket) and
              n.raised_at < ^stale
        ),
        set: [raised_at: now]
      )

    count == 1
  end

  @doc "Give the claim up, because the notice could not be raised and is to be tried again."
  @spec release(String.t(), integer()) :: :ok
  def release(subject, period) do
    Repo.delete_all(from n in __MODULE__, where: n.subject == ^subject and n.period == ^period)

    :ok
  end

  @doc "Say where the notice was raised."
  @spec raised(String.t(), integer(), String.t()) :: :ok
  def raised(subject, period, ticket) do
    Repo.update_all(
      from(n in __MODULE__, where: n.subject == ^subject and n.period == ^period),
      set: [ticket: ticket]
    )

    :ok
  end
end
