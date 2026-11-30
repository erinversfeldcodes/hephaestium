defmodule ControlPlane.Repo.Migrations.AllowPushedWorkloads do
  use Ecto.Migration

  def up do
    drop constraint(:workloads, :state_is_known)

    create constraint(:workloads, :state_is_known,
             check:
               "state in ('queued', 'preparing', 'running', 'gating', 'completed', 'failed', 'blocked', 'timed_out', 'cancelled', 'not_needed', 'limited', 'pushed', 'opening')"
           )
  end

  def down do
    execute "update workloads set state = 'failed' where state in ('pushed', 'opening')"
    drop constraint(:workloads, :state_is_known)

    create constraint(:workloads, :state_is_known,
             check:
               "state in ('queued', 'preparing', 'running', 'gating', 'completed', 'failed', 'blocked', 'timed_out', 'cancelled', 'not_needed', 'limited')"
           )
  end
end
