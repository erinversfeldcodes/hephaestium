defmodule ControlPlane.Repo.Migrations.AllowActionJudgedLabels do
  use Ecto.Migration

  # A person may now label a call the action judge judged, as well as a finding, a requirement and
  # a skill. The check is the list of what may be labelled, so it is made again with the new kind.
  def up do
    drop constraint(:judge_labels, :subject_kind_is_known)

    create constraint(:judge_labels, :subject_kind_is_known,
             check:
               "subject_kind in ('finding', 'requirement_verdict', 'skill_followed', 'action_judged')"
           )
  end

  def down do
    execute "DELETE FROM judge_labels WHERE subject_kind = 'action_judged'"
    drop constraint(:judge_labels, :subject_kind_is_known)

    create constraint(:judge_labels, :subject_kind_is_known,
             check: "subject_kind in ('finding', 'requirement_verdict', 'skill_followed')"
           )
  end
end
