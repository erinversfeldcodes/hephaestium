defmodule ControlPlane.JudgeLabel do
  @moduledoc """
  A person's call on one thing a model judge said: a finding a lens raised, a requirement a
  completeness verdict called met or not met, or whether a skill was followed. Both calls are
  `pass` or `fail`, so that one measure serves every judge: a finding is the judge's `fail`
  (it says something is wrong), a requirement is `pass` when met, and a skill is `pass` when it
  was followed.
  """
  use Ecto.Schema

  @primary_key false
  schema "judge_labels" do
    field :subject_kind, :string, primary_key: true
    field :subject_id, :string, primary_key: true
    field :workload_id, :binary_id
    field :repository, :string
    field :judge, :string
    field :judge_call, :string
    field :person_call, :string
    field :labelled_by, :string
    field :at, :utc_datetime_usec
    field :model, :string
    field :version, :string
  end
end
