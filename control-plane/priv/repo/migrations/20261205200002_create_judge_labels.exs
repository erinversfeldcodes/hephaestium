defmodule ControlPlane.Repo.Migrations.CreateJudgeLabels do
  use Ecto.Migration

  # A person's call on one thing a model judge said, kept beside the judge's own call and the
  # model and release it was made under, so that how often the judge is right can be measured
  # again after each change of either. A subject has one label; labelling it again replaces it.
  def change do
    create table(:judge_labels, primary_key: false) do
      add :subject_kind, :text, primary_key: true
      add :subject_id, :text, primary_key: true

      add :workload_id, references(:workloads, type: :binary_id, on_delete: :delete_all),
        null: false

      add :repository, :text, null: false
      add :judge, :text, null: false
      add :judge_call, :text, null: false
      add :person_call, :text, null: false
      add :labelled_by, :text, null: false
      add :at, :utc_datetime_usec, null: false
      add :model, :text
      add :version, :text
    end

    create constraint(:judge_labels, :subject_kind_is_known,
             check: "subject_kind in ('finding', 'requirement_verdict', 'skill_followed')"
           )

    create constraint(:judge_labels, :calls_are_known,
             check: "judge_call in ('pass', 'fail') and person_call in ('pass', 'fail')"
           )

    create index(:judge_labels, [:repository, :judge])
    create index(:judge_labels, [:workload_id])
  end
end
