defmodule ControlPlane.Repo.Migrations.OfferLensApprovalsForLabelling do
  use Ecto.Migration

  # A person may now label an approval a lens gave, so that the share of approvals that were wrong
  # (a lens's false passes) can be measured. The model of a label was the model the run was asked
  # for; it is now the model that answered, and where that is not known the one asked for is marked
  # `asked:`, so the labels already kept are marked the same way.
  def up do
    drop constraint(:judge_labels, :subject_kind_is_known)

    create constraint(:judge_labels, :subject_kind_is_known,
             check:
               "subject_kind in ('finding', 'requirement_verdict', 'skill_followed', 'action_judged', 'lens_approval')"
           )

    execute """
    UPDATE judge_labels
       SET model = 'asked:' || model
     WHERE model IS NOT NULL AND model <> '' AND model NOT LIKE 'asked:%'
    """
  end

  def down do
    execute "DELETE FROM judge_labels WHERE subject_kind = 'lens_approval'"
    execute "UPDATE judge_labels SET model = substr(model, 7) WHERE model LIKE 'asked:%'"
    drop constraint(:judge_labels, :subject_kind_is_known)

    create constraint(:judge_labels, :subject_kind_is_known,
             check:
               "subject_kind in ('finding', 'requirement_verdict', 'skill_followed', 'action_judged')"
           )
  end
end
