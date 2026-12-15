defmodule ControlPlane.OutcomesTest do
  @moduledoc """
  What the control plane already keeps, read as outcomes: delivery, review rounds, rework, cost,
  time and what was found after the merge, grouped by skill, lens, Athenaeum release and model,
  each with its sample size and what is not known, and with the change's and the ticket's size
  so that like is compared with like.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Test
  import Plug.Conn
  import Ecto.Query, only: [from: 2]

  alias ControlPlane.Api.{Router, Session, Settings, UsedStates}
  alias ControlPlane.{Fixtures, LaterFix, Outcomes, PullRequest, Workload, Workloads}

  @repository "erinversfeldcodes/gazebolang"

  # The first moment of the test's own world: two days before it began, taken once for the test
  # so that its runs are all placed from the same instant.
  setup do
    Process.put(:start, DateTime.add(DateTime.utc_now(), -2 * 86_400, :second))
    :ok
  end

  defp start, do: Process.get(:start)

  # A workload of a ticket, made `hours` after the start, in the state and with the record given.
  defp run(ticket, hours, opts) do
    id = Ecto.UUID.generate()
    body = opts[:body] || String.duplicate("b", 500)

    document =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(ticket))
      |> put_in(["ticket", "body"], body)
      |> put_in(["ticket", "subIssues"], opts[:sub_issues] || 0)
      |> Map.merge(opts[:document] || %{})

    {:ok, _} = Workloads.create(document)
    at = DateTime.add(start(), round(hours * 3600), :second)

    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [state: opts[:state] || "completed", inserted_at: at, finished_at: at]
    )

    if opts[:record], do: Workloads.keep_record(id, opts[:record])
    id
  end

  defp pull(number),
    do: %{
      "url" => "https://github.com/#{@repository}/pull/#{number}",
      "number" => Integer.to_string(number)
    }

  defp sized(number, files, added, deleted),
    do:
      Map.merge(pull(number), %{
        "filesChanged" => files,
        "linesAdded" => added,
        "linesDeleted" => deleted
      })

  defp skills(names),
    do: Enum.map(names, &%{"name" => &1, "sha256" => "x", "use" => "USE_REQUIRED"})

  defp implementation(ticket, hours, opts) do
    record =
      %{
        "skills" => skills(opts[:skills] || []),
        "modelsAnswered" => opts[:models] || [],
        "provenance" => if(opts[:tag], do: %{"athenaeumTag" => opts[:tag]}, else: %{}),
        "costs" => opts[:costs] || [%{"unit" => "COST_UNIT_USD", "amount" => 1.0}]
      }
      |> then(&if(opts[:pull], do: Map.put(&1, "pullRequest", opts[:pull]), else: &1))

    run(ticket, hours, Keyword.merge(opts, record: record))
  end

  defp review(ticket, hours, lens, verdict) do
    run(ticket, hours,
      document: %{"review" => %{"lens" => lens}},
      record: %{
        "review" => %{"lens" => lens, "verdict" => verdict, "findings" => []},
        "costs" => [%{"unit" => "COST_UNIT_USD", "amount" => 0.25}]
      }
    )
  end

  defp revision(ticket, hours),
    do: run(ticket, hours, document: %{"revision" => %{"attempt" => 1}}, record: %{})

  defp judged(ticket, hours, verdict),
    do:
      run(ticket, hours,
        document: %{"completeness" => %{}},
        record: %{"completeness" => %{"verdict" => verdict}}
      )

  defp pull_request(number, state, hours_after_start, base_checks \\ nil) do
    Repo.insert!(
      %PullRequest{
        repository: @repository,
        number: number,
        url: "https://github.com/#{@repository}/pull/#{number}",
        state: state,
        checks: "passing",
        head_sha: String.duplicate("a", 40),
        base_checks: base_checks,
        changed_at: DateTime.add(start(), round(hours_after_start * 3600), :second),
        refreshed_at: DateTime.utc_now()
      },
      on_conflict: :replace_all,
      conflict_target: [:repository, :number]
    )
  end

  # Three tickets. #1 is delivered after one revision and two reviews, and judged met after the
  # merge. #2 failed and opened nothing. #3 opened a pull request that is still open, spent only
  # tokens, and has no recorded size.
  defp world do
    implementation(1, 0,
      skills: ["tdd", "refactor"],
      models: ["m-one"],
      tag: "v1",
      pull: sized(10, 3, 40, 10)
    )

    review(1, 1, "elixir", "needs_revision")
    revision(1, 1.5)
    review(1, 2, "elixir", "approved")
    pull_request(10, "merged", 4)
    judged(1, 5, "met")

    implementation(2, 0,
      skills: ["tdd"],
      models: ["m-two"],
      tag: "v1",
      state: "failed",
      costs: [%{"unit" => "COST_UNIT_USD", "amount" => 0.5}]
    )

    implementation(3, 0,
      skills: ["other"],
      models: ["m-one"],
      pull: pull(12),
      body: String.duplicate("b", 1_500),
      costs: [%{"unit" => "COST_UNIT_TOKENS", "amount" => 9000.0}]
    )

    pull_request(12, "open", 1)
    :ok
  end

  defp group(report, name), do: Enum.find(report.groups, &(&1.name == name))

  describe "a ticket whose goal another pull request landed" do
    setup do
      world()

      # Ticket 4 opened a pull request that was closed unmerged, because a sibling's merge made
      # its change redundant; the settle step recorded the landing on its run.
      id = implementation(4, 0, skills: ["tdd"], pull: pull(13))
      pull_request(13, "closed", 3)

      :ok =
        Workloads.keep_landed_elsewhere(id, %{
          "commits" => [%{"sha" => "a1b2c3d", "pullRequest" => 102}]
        })

      :ok
    end

    test "is met by another change: neither delivered nor not delivered, and counted apart" do
      report = Outcomes.report("skill", 28)

      assert %{delivered: 1, not_delivered: 1, met_elsewhere: 1, open: 1, rate: 0.5} =
               report.all.delivery

      assert %{delivered: 1, not_delivered: 1, met_elsewhere: 1, open: 0, rate: 0.5} =
               group(report, "tdd").delivery
    end

    test "planted: a sibling-landed ticket is not counted as a failure in the delivery rate" do
      report = Outcomes.report("skill", 28)
      refute report.all.delivery.not_delivered == 2
      assert report.all.delivery.rate == 0.5
    end
  end

  describe "grouped by skill" do
    setup do
      world()
    end

    test "each skill has its sample size, and a ticket is counted under each skill it used" do
      report = Outcomes.report("skill", 28)

      assert report.tickets == 3
      assert group(report, "tdd").tickets == 2
      assert group(report, "refactor").tickets == 1
      assert group(report, "other").tickets == 1
      assert report.all.tickets == 3
    end

    test "delivery is what merged over what was decided, and what is still open is counted apart" do
      report = Outcomes.report("skill", 28)

      assert %{delivered: 1, not_delivered: 1, open: 0, rate: 0.5} = group(report, "tdd").delivery

      assert %{delivered: 0, not_delivered: 0, open: 1, rate: nil} =
               group(report, "other").delivery

      assert %{delivered: 1, not_delivered: 1, open: 1, rate: 0.5} = report.all.delivery
    end

    test "rework is the revisions, and review rounds the most reviews one lens made" do
      report = Outcomes.report("skill", 28)

      assert %{known: 2, unknown: 0, mean: 0.5} = group(report, "tdd").rework
      # Only #1 was reviewed: two rounds of one lens. #2 was never reviewed, which is unknown.
      assert %{known: 1, unknown: 1, mean: 2.0, median: 2.0} = group(report, "tdd").review_rounds
    end

    test "a review round is a review that gave a verdict, up to the one that approved: later reviews are not rounds" do
      implementation(30, 0, skills: ["rounds"], pull: pull(30))
      review(30, 1, "elixir", "needs_revision")
      review(30, 2, "elixir", "approved")
      # The pull request changed after it was approved and was read again.
      review(30, 3, "elixir", "approved")
      review(30, 4, "elixir", "needs_revision")

      assert %{known: 1, mean: 2.0, median: 2.0} =
               group(Outcomes.report("skill", 28), "rounds").review_rounds
    end

    test "a lens that never approved has every round it made" do
      implementation(31, 0, skills: ["never"], pull: pull(31))
      review(31, 1, "elixir", "needs_revision")
      review(31, 2, "elixir", "needs_revision")

      assert %{known: 1, mean: 2.0} = group(Outcomes.report("skill", 28), "never").review_rounds
    end

    test "cost is the dollars the ledger holds, and a ticket that spent only tokens is unknown" do
      report = Outcomes.report("skill", 28)

      # #1 spent 1.0 + 0.25 + 0.25; #2 spent 0.5.
      assert %{known: 2, unknown: 0, mean: 1.0} = group(report, "tdd").cost_usd
      assert %{known: 0, unknown: 1, mean: nil, median: nil} = group(report, "other").cost_usd
    end

    test "time is hours from the first run to the merge, known only for what merged" do
      tdd = group(Outcomes.report("skill", 28), "tdd")

      assert %{known: 1, unknown: 1, mean: 4.0} = tdd.hours_to_merge
    end

    test "the verdict after the merge is counted by what it said, and an unjudged merge is unknown" do
      tdd = group(Outcomes.report("skill", 28), "tdd")

      assert %{met: 1, not_met: 0, owed: 0, other: 0, unjudged: 0, rate: 1.0} = tdd.post_merge
    end

    test "a merge that was not judged yet is counted as unjudged and gives no rate" do
      implementation(4, 0, skills: ["solo"], pull: pull(14))
      pull_request(14, "merged", 1)

      assert %{met: 0, unjudged: 1, rate: nil} =
               group(Outcomes.report("skill", 28), "solo").post_merge
    end

    test "a judgement made before the merge is not the verdict after it" do
      implementation(5, 0, skills: ["early"], pull: pull(15))
      judged(5, 0.5, "met")
      pull_request(15, "merged", 1)

      assert %{met: 0, unjudged: 1} = group(Outcomes.report("skill", 28), "early").post_merge
    end

    test "a ticket whose runs recorded no skills is under unknown, never under a guess" do
      implementation(6, 0, models: ["m-one"])

      report = Outcomes.report("skill", 28)
      assert group(report, "unknown").tickets == 1
    end

    defp later_fix(workload, kind, ref) do
      Repo.insert!(%LaterFix{
        repository: @repository,
        kind: kind,
        ref: ref,
        delivered_pull_request: 10,
        workload_id: workload,
        at: DateTime.utc_now(),
        detected_at: DateTime.utc_now()
      })
    end

    defp delivering_run(ticket),
      do:
        Repo.one(
          from(w in Workload,
            where: w.ticket_number == ^ticket and is_nil(fragment("?->'review'", w.workload)),
            order_by: [w.inserted_at],
            limit: 1,
            select: w.id
          )
        )

    defp revising_run(ticket),
      do:
        Repo.one(
          from(w in Workload,
            where:
              w.ticket_number == ^ticket and not is_nil(fragment("?->'revision'", w.workload)),
            limit: 1,
            select: w.id
          )
        )

    test "later fixes are counted for a merged ticket in a repository that is read, and unknown for any other" do
      Application.put_env(:control_plane, :settle, completeness: [@repository])
      later_fix(delivering_run(1), "revert", "aaa")
      later_fix(delivering_run(1), "follow_up_ticket", "90")
      later_fix(delivering_run(1), "follow_up_ticket", "91")
      later_fix(revising_run(1), "revert", "bbb")
      later_fix(revising_run(1), "follow_up_ticket", "92")

      report = Outcomes.report("skill", 28)
      assert report.later_fixes.status == "measured"
      assert report.later_fixes.window_days == ControlPlane.LaterFixes.window_days()

      # #1 merged, and what came after the runs that delivered it is added up: two reverts and
      # three follow-up tickets. #2 and #3 did not merge, so there is nothing for a fix to follow.
      assert %{known: 1, unknown: 1, revert: 2, follow_up_ticket: 3, person_fix: 0, with_any: 1} =
               group(report, "tdd").later_fixes

      Application.put_env(:control_plane, :settle, completeness: [])
      report = Outcomes.report("skill", 28)

      assert %{known: 0, unknown: 2, revert: 0, with_any: 0} = group(report, "tdd").later_fixes
      assert report.later_fixes.status == "not_read"
    end

    test "a merged ticket in a read repository that nothing came after is known, with none" do
      Application.put_env(:control_plane, :settle, completeness: [@repository])

      assert %{known: 1, revert: 0, follow_up_ticket: 0, person_fix: 0, with_any: 0} =
               group(Outcomes.report("skill", 28), "refactor").later_fixes
    end
  end

  describe "a merge onto a base that was already red" do
    # Three merged tickets of one skill, each reverted once, onto a red, a green and an unread
    # base. A revert that follows a merge onto a red base is not that ticket's failure.
    setup do
      Application.put_env(:control_plane, :settle, completeness: [@repository])

      for {ticket, number, base} <- [{11, 31, "red"}, {12, 32, "green"}, {13, 33, nil}] do
        implementation(ticket, 0, skills: ["bases"], pull: pull(number))
        pull_request(number, "merged", 3, base)

        Repo.insert!(%LaterFix{
          repository: @repository,
          kind: "revert",
          ref: "sha-#{ticket}",
          delivered_pull_request: number,
          workload_id: delivering_run(ticket),
          at: DateTime.utc_now(),
          detected_at: DateTime.utc_now()
        })
      end

      on_exit(fn -> Application.put_env(:control_plane, :settle, completeness: []) end)
      :ok
    end

    test "the red one is not a later fix, the green one is, and the unread one is counted and called unknown" do
      row = group(Outcomes.report("skill", 28), "bases")

      assert %{known: 2, unknown: 0, left_out: 1, revert: 2, with_any: 2} = row.later_fixes
      assert %{green: 1, red: 1, unknown: 1, left_out: 1} = row.base_checks
    end

    test "the report says how many tickets it left out for the base" do
      report = Outcomes.report("skill", 28)

      assert report.left_out_for_red_base == 1
      assert report.all.base_checks == %{green: 1, red: 1, unknown: 1, left_out: 1}
    end

    test "a red base is left out of the post-merge verdicts too" do
      judged(11, 5, "not_met")
      judged(12, 5, "met")

      row = group(Outcomes.report("skill", 28), "bases")
      assert %{met: 1, not_met: 0} = row.post_merge
    end

    test "a ticket that has not merged has no base state to leave it out for" do
      implementation(14, 0, skills: ["bases"], pull: pull(34))
      pull_request(34, "open", 3, "red")

      assert %{green: 1, red: 1, unknown: 1, left_out: 1} =
               group(Outcomes.report("skill", 28), "bases").base_checks
    end
  end

  describe "grouped by lens, release and model" do
    setup do
      world()
    end

    test "lens: the lens's own rounds, and what was never reviewed is unknown" do
      report = Outcomes.report("lens", 28)

      assert group(report, "elixir").tickets == 1
      assert %{known: 1, mean: 2.0} = group(report, "elixir").review_rounds
      assert group(report, "unknown").tickets == 2
    end

    test "release: the Athenaeum tag the implementation ran under, and none recorded is unknown" do
      report = Outcomes.report("release", 28)

      assert group(report, "v1").tickets == 2
      assert group(report, "unknown").tickets == 1
    end

    test "model: the models that answered, a ticket under each of them" do
      report = Outcomes.report("model", 28)

      assert group(report, "m-one").tickets == 2
      assert group(report, "m-two").tickets == 1
      assert group(report, "m-two").delivery.not_delivered == 1
    end

    test "a group that is not one of the four is refused" do
      assert Outcomes.report("colour", 28) == {:error, :group}
    end
  end

  describe "size, so that like is compared with like" do
    setup do
      world()
    end

    test "a change is small, medium or large by its lines, and one with no recorded size is unknown" do
      all = Outcomes.report("skill", 28).all

      assert all.change_sizes == %{small: 1, medium: 0, large: 0, unknown: 2}
    end

    test "the bands are where the ADR draws them" do
      implementation(7, 0, skills: ["b"], pull: sized(20, 4, 99, 0))
      implementation(8, 0, skills: ["b"], pull: sized(21, 4, 100, 0))
      implementation(9, 0, skills: ["b"], pull: sized(22, 4, 400, 99))
      implementation(10, 0, skills: ["b"], pull: sized(23, 4, 400, 100))

      assert %{small: 1, medium: 2, large: 1, unknown: 0} =
               group(Outcomes.report("skill", 28), "b").change_sizes
    end

    test "a ticket is sized by its body, and an epic is one with sub-issues" do
      implementation(11, 0, skills: ["t"], body: String.duplicate("b", 999))
      implementation(12, 0, skills: ["t"], body: String.duplicate("b", 1_000))
      implementation(13, 0, skills: ["t"], body: String.duplicate("b", 4_000))
      implementation(14, 0, skills: ["t"], body: "x", sub_issues: 3)

      assert %{small: 1, medium: 1, large: 1, epic: 1, unknown: 0} =
               group(Outcomes.report("skill", 28), "t").ticket_sizes
    end

    test "asking for one change size compares only tickets of it" do
      small = Outcomes.report("skill", 28, change_size: "small")

      assert small.tickets == 1
      assert group(small, "tdd").tickets == 1
      assert group(small, "other") == nil

      unknown = Outcomes.report("skill", 28, change_size: "unknown")
      assert unknown.tickets == 2
    end

    test "asking for one ticket size compares only tickets of it" do
      medium = Outcomes.report("skill", 28, ticket_size: "medium")

      assert medium.tickets == 1
      assert group(medium, "other").tickets == 1
    end

    test "a size that is not a band is refused" do
      assert Outcomes.report("skill", 28, change_size: "huge") == {:error, :change_size}
      assert Outcomes.report("skill", 28, ticket_size: "huge") == {:error, :ticket_size}
    end

    test "the size is that of the first delivery, so a revision's own does not replace it" do
      revised = Outcomes.report("skill", 28).all
      # #1 had a revision (no size of its own) and is still the small change it was delivered as.
      assert revised.change_sizes.small == 1
    end
  end

  describe "the window" do
    test "a ticket first run before the window is not in it" do
      world()
      id = run(20, 0, record: %{"skills" => skills(["old"])})

      Repo.update_all(from(w in Workload, where: w.id == ^id),
        set: [inserted_at: DateTime.add(DateTime.utc_now(), -40 * 86_400, :second)]
      )

      refute group(Outcomes.report("skill", 28), "old")
      assert group(Outcomes.report("skill", 60), "old")
    end

    test "every measure's known and unknown add up to the sample" do
      world()
      report = Outcomes.report("skill", 28)

      for row <- [report.all | report.groups],
          measure <- [:review_rounds, :rework, :cost_usd, :hours_to_merge] do
        stat = Map.fetch!(row, measure)

        assert stat.known + stat.unknown == row.tickets,
               "#{row.name} #{measure}: #{inspect(stat)} for #{row.tickets} tickets"
      end
    end
  end

  describe "over the API" do
    @secret String.duplicate("k", 64)

    defp settings do
      Settings.build!(
        secret_key_base: @secret,
        client_id: "the-client-id",
        client_secret: "the-client-secret",
        base_url: "https://heph.test",
        allowed_logins: ["octocat"],
        github: ControlPlane.StandInGitHubLogin,
        session_ttl: 3600,
        poll_ms: 20
      )
    end

    setup do
      start_supervised!(UsedStates)
      world()
    end

    defp get_outcomes(query, signed_in \\ true) do
      conn = conn(:get, "/api/outcomes" <> query)

      conn =
        if signed_in,
          do:
            put_req_header(
              conn,
              "cookie",
              "heph_session=" <> Session.token("octocat", settings())
            ),
          else: conn

      Router.call(conn, Router.init(settings: settings()))
    end

    test "is behind the login" do
      assert get_outcomes("?group=skill", false).status == 401
    end

    test "answers a group with its rows under their names" do
      conn = get_outcomes("?group=skill&days=28")
      body = Jason.decode!(conn.resp_body)

      assert conn.status == 200
      assert body["group"] == "skill"
      assert body["days"] == 28
      assert body["tickets"] == 3
      tdd = Enum.find(body["groups"], &(&1["name"] == "tdd"))
      assert tdd["tickets"] == 2

      assert tdd["delivery"] == %{
               "delivered" => 1,
               "not_delivered" => 1,
               "met_elsewhere" => 0,
               "open" => 0,
               "rate" => 0.5
             }

      assert tdd["cost_usd"]["known"] == 2
      assert tdd["change_sizes"] == %{"small" => 1, "medium" => 0, "large" => 0, "unknown" => 1}
      assert body["later_fixes"]["status"] == "not_read"
      assert Map.has_key?(tdd["later_fixes"], "known")

      assert tdd["base_checks"] == %{"green" => 0, "red" => 0, "unknown" => 1, "left_out" => 0}
      assert body["left_out_for_red_base"] == 0

      for measure <- ["review_rounds", "rework", "cost_usd", "hours_to_merge"],
          do: assert(Map.has_key?(tdd[measure], "median"), "#{measure} has its median")

      assert is_map(body["bands"])
    end

    test "takes the size filters" do
      body = Jason.decode!(get_outcomes("?group=skill&change_size=small").resp_body)
      assert body["tickets"] == 1
      assert body["filters"] == %{"change_size" => "small", "ticket_size" => nil}
    end

    test "refuses a group, a range or a size that is not one" do
      for query <- [
            "",
            "?group=colour",
            "?group=skill&days=0",
            "?group=skill&days=367",
            "?group=skill&days=x",
            "?group=skill&change_size=huge",
            "?group=skill&ticket_size=huge"
          ] do
        assert get_outcomes(query).status == 400, "#{query} was not refused"
      end
    end
  end
end
