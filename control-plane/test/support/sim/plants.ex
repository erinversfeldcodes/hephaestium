defmodule ControlPlane.Sim.Plants do
  @moduledoc """
  Deliberate faults planted in the control plane or in the simulation's handling of it, to show
  that each check of the audit fails when its hypothesis is false. A check that has never been
  seen to fail proves nothing.

  | Plant | What is broken | The check that must fail |
  | --- | --- | --- |
  | `:epic_index_removed` | the database no longer refuses a second delivery of an epic | `one_delivery_per_epic` |
  | `:lease_expiry_skipped` | a lapsed lease can never be let go, as if the sweep skipped expiry | `no_lease_past_expiry` |
  | `:branch_rule_bypassed` | a worker takes a workload without the rule of one live run for a ticket | `no_ticket_with_two_live_runs` |
  | `:recording_skipped` | no webhook and no poll ever records a pull request | `merges_recorded_once` |
  | `:notice_unclaimed` | a red main is told without taking the claim, so two callers each make a ticket | `red_main_answered_once` |
  | `:red_main_ignored` | nothing answers a red main | `red_main_answered_once` |
  | `:spend_written_twice` | a run's spend is also written under a second source | `spend_counted_once` |
  | `:settle_skipped` | the pass that opens pull requests never runs | `no_lost_workload` |
  """

  alias ControlPlane.Repo

  @doc "All the plants."
  def all,
    do: [
      :epic_index_removed,
      :lease_expiry_skipped,
      :branch_rule_bypassed,
      :recording_skipped,
      :notice_unclaimed,
      :red_main_ignored,
      :spend_written_twice,
      :settle_skipped
    ]

  @doc "Break what a plant breaks in the database. Others are read by the simulation itself."
  def install(plants) do
    if :epic_index_removed in plants,
      do: Repo.query!("DROP INDEX IF EXISTS workloads_one_delivery_per_epic")

    if :lease_expiry_skipped in plants do
      Repo.query!("""
      CREATE OR REPLACE FUNCTION sim_keep_lapsed_leases() RETURNS trigger AS $$
      BEGIN
        IF OLD.active AND NOT NEW.active AND OLD.expires_at <= now() THEN RETURN NULL; END IF;
        RETURN NEW;
      END $$ LANGUAGE plpgsql
      """)

      Repo.query!("DROP TRIGGER IF EXISTS sim_keep_lapsed_leases ON workload_leases")

      Repo.query!("""
      CREATE TRIGGER sim_keep_lapsed_leases BEFORE UPDATE ON workload_leases
        FOR EACH ROW EXECUTE FUNCTION sim_keep_lapsed_leases()
      """)
    end

    :ok
  end

  @doc "Put back everything `install/1` broke. Safe to call when nothing was planted."
  def remove do
    Repo.query!("DROP TRIGGER IF EXISTS sim_keep_lapsed_leases ON workload_leases")
    Repo.query!("DROP FUNCTION IF EXISTS sim_keep_lapsed_leases()")

    Repo.query!("""
    CREATE UNIQUE INDEX IF NOT EXISTS workloads_one_delivery_per_epic
      ON workloads (repository, ticket_number) WHERE assembly_branch IS NOT NULL
    """)

    :ok
  end

  @doc """
  A worker takes a queued workload whose ticket another run is under way for, with no regard for
  the rule that one ticket has one live run. Returns what a claim would: the workload, its
  ticket and the number its first event takes.
  """
  def rogue_claim(token_id) do
    result =
      Repo.query!(
        """
        UPDATE workloads SET state = 'preparing', claimed_at = now(), updated_at = now()
         WHERE id = (
           SELECT q.id FROM workloads q
            WHERE q.state = 'queued' AND NOT (q.workload ? 'review')
              AND EXISTS (SELECT 1 FROM workloads o
                           WHERE o.repository = q.repository AND o.ticket_number = q.ticket_number
                             AND o.id <> q.id AND o.state IN ('preparing', 'running', 'gating'))
            ORDER BY q.inserted_at, q.id LIMIT 1 FOR UPDATE SKIP LOCKED)
        RETURNING id::text, ticket_number
        """,
        []
      )

    case result.rows do
      [[id, ticket]] ->
        Repo.query!(
          """
          INSERT INTO workload_leases (workload_id, token_id, active, expires_at, requeues, inserted_at, updated_at)
          VALUES ($1, $2, true, now() + interval '120 seconds', 0, now(), now())
          ON CONFLICT (workload_id) DO UPDATE SET token_id = $2, active = true,
            expires_at = now() + interval '120 seconds', updated_at = now()
          """,
          [Ecto.UUID.dump!(id), Ecto.UUID.dump!(token_id)]
        )

        {:ok, id, Integer.to_string(ticket), ControlPlane.Leases.next_sequence(id)}

      [] ->
        :none
    end
  end

  @doc "Write what a run spent a second time, as another source's estimate of the same cost."
  def spend_twice(workload) do
    Repo.query!(
      """
      INSERT INTO spend_entries (id, workload_id, step, kind, round, unit, source, amount, repository,
                                 ticket_number, occurred_at, recorded_at)
      SELECT gen_random_uuid(), workload_id, step, kind, round, unit, 'estimated', amount, repository,
             ticket_number, occurred_at, recorded_at
        FROM spend_entries WHERE workload_id = $1 AND source = 'reported'
      """,
      [Ecto.UUID.dump!(workload)]
    )

    :ok
  end
end
