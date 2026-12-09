defmodule ControlPlane.Repo.Migrations.NameTheNoticeClaimsForWhatTheyHold do
  use Ecto.Migration

  # The table held the claim to tell a burnt budget and, since alerts were told by the same route,
  # the claim to tell an alert. It is named for the claim, and its key for what it is a claim on.
  def change do
    rename table(:slo_notices), to: table(:notice_claims)
    rename table(:notice_claims), :indicator, to: :subject
  end
end
