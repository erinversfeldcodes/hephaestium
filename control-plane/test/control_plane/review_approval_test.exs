defmodule ControlPlane.ReviewApprovalTest do
  @moduledoc """
  When a pull request is approved on GitHub by the review App: only when every lens that
  blocks has approved the head commit, once for a head commit, and never on a partial
  yes. GitHub is the stand-in `gh`; the App's token is a fixed one, so what is proven
  here is when an approval is asked for and how, and not that GitHub counts it (the
  review App test and a real pull request show that).
  """

  use ControlPlane.DataCase
  use Oban.Testing, repo: ControlPlane.Repo

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Events, Reviews, Settle, StandInGitHub, Workloads}
  alias ControlPlane.Workload

  @repo "erinversfeldcodes/gazebolang"
  @athenaeum "erinversfeldcodes/athenaeum"
  @ref "v0.17.0"
  @issue "repos/#{@repo}/issues/12"
  @pr_url "https://github.com/#{@repo}/pull/52"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"
  @other "0000000000000000000000000000000000000001"
  @pull "repos/#{@repo}/pulls/52"
  @reviews "repos/#{@repo}/pulls/52/reviews"
  @rules "repos/#{@repo}/rules/branches/main"
  @runs "repos/#{@repo}/commits/#{@sha}/check-runs?per_page=100"
  @files "repos/#{@repo}/pulls/52/files"
  @manifest "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{@sha}"
  @bot "hephaestium-reviewer[bot]"
  @token "fake-installation-token-1234"
  @packs ["elixir", "rust", "python", "sql", "typescript"]

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-approval-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    previous_settle = Application.get_env(:control_plane, :settle)
    previous_app = Application.get_env(:control_plane, :review_app)

    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])

    Application.put_env(:control_plane, :settle,
      reviews: [@repo],
      athenaeum_ref: @ref,
      revisions: 2
    )

    app(true)

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.put_env(:control_plane, :settle, previous_settle)
      Application.put_env(:control_plane, :review_app, previous_app)
      File.rm_rf(dir)
    end)

    {:ok, record} = Workloads.create(workload())
    id = record.id
    {:ok, _} = Events.append(id, event(id, 1, started()))
    {:ok, _} = Events.append(id, event(id, 2, finished("OUTCOME_COMPLETED", "")))

    Workloads.keep_record(id, %{
      "outcome" => "OUTCOME_COMPLETED",
      "pullRequest" => %{"url" => @pr_url}
    })

    StandInGitHub.respond(gh, @pull, pull())
    StandInGitHub.respond(gh, @rules, [])
    StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "completed", "success")]))
    StandInGitHub.respond(gh, @files, Enum.map(@packs, &%{"filename" => "#{&1}/a"}))
    StandInGitHub.respond_text(gh, @manifest, "schema_version = 0\n")

    StandInGitHub.heph_lenses(gh, %{
      "lenses" => Enum.map(@packs, &%{"pack" => &1, "components" => [&1]}),
      "unpacked" => [],
      "unowned" => []
    })

    for pack <- @packs, do: lens(gh, pack, "---\nname: #{pack}\nblocking: true\n---\nthe lens")

    StandInGitHub.respond(
      gh,
      "repos/#{@athenaeum}/contents/packs?ref=#{@ref}",
      Enum.map(@packs, &%{"name" => &1, "type" => "dir"})
    )

    StandInGitHub.respond(gh, @reviews, [])
    {:ok, _} = Reviews.request(Workloads.get(id), pull_map()["head"]["sha"], "52")
    %{gh: gh, id: id}
  end

  # The App is on (with a token that is always the same), or not configured.
  defp app(true),
    do:
      Application.put_env(:control_plane, :review_app,
        app_id: "5862313",
        key_file: "/nonexistent/key.pem",
        token: fn _repository -> {:ok, %{token: @token, login: @bot}} end
      )

  defp app(false), do: Application.put_env(:control_plane, :review_app, [])

  defp lens(gh, pack, text),
    do:
      StandInGitHub.respond_text(
        gh,
        "repos/#{@athenaeum}/contents/packs/#{pack}/review.md?ref=#{@ref}",
        text
      )

  defp pull_map,
    do: %{
      "state" => "open",
      "merged" => false,
      "head" => %{"sha" => @sha, "ref" => "heph/12-x", "repo" => %{"full_name" => @repo}},
      "base" => %{"ref" => "main"}
    }

  defp pull, do: pull_map()

  defp run(id, name, status, conclusion),
    do: %{"id" => id, "name" => name, "status" => status, "conclusion" => conclusion}

  defp runs(list), do: %{"total_count" => length(list), "check_runs" => list}

  defp result(id), do: Enum.find(Settle.run(), &(&1.workload_id == id)).result

  defp approvals(gh),
    do: for({"POST", @reviews, fields} <- StandInGitHub.writes(gh), do: fields)

  defp labels(gh),
    do: for({"POST", @issue <> "/labels", [field]} <- StandInGitHub.writes(gh), do: field)

  defp review(id, lens) do
    Repo.one!(
      from(w in Workload,
        where:
          w.parent_id == ^id and fragment("?->'review'->>'lens' = ?", w.workload, ^lens) and
            fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@sha),
        order_by: [desc: w.inserted_at, desc: w.id],
        limit: 1
      )
    )
  end

  defp asks_of(id, lens) do
    Repo.aggregate(
      from(w in Workload,
        where:
          w.parent_id == ^id and fragment("?->'review'->>'lens' = ?", w.workload, ^lens) and
            fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@sha)
      ),
      :count
    )
  end

  # A review that ends without a verdict is asked for again until the lens has been asked as
  # often as it will be, so that it ends for good, which is what these tests are about.
  defp ended(id, lens, state, verdict \\ nil) do
    record = if verdict, do: %{"review" => verdict}, else: %{}

    Repo.update_all(from(w in Workload, where: w.id == ^review(id, lens).id),
      set: [state: state, record: record]
    )

    said? =
      state == "completed" and is_map(verdict) and verdict["commit"] == @sha and
        verdict["lens"] == lens and
        verdict["verdict"] in ["approved", "needs_revision", "failed"]

    if not said? and state != "cancelled" and asks_of(id, lens) < 3 do
      {:ok, _} = Reviews.request(Workloads.get(id), @sha, "52")
      ended(id, lens, state, verdict)
    end

    :ok
  end

  defp said(lens, kind, findings \\ [], sha \\ @sha),
    do: %{
      "schema_version" => 0.0,
      "lens" => lens,
      "commit" => sha,
      "verdict" => kind,
      "findings" => findings,
      "notes" => []
    }

  defp approve(id, packs),
    do: for(pack <- packs, do: ended(id, pack, "completed", said(pack, "approved")))

  defp finding(blocking?),
    do: %{
      "severity" => if(blocking?, do: "P1", else: "P3"),
      "blocking" => blocking?,
      "title" => "A finding",
      "evidence" => "src/lib.rs:12",
      "revision" => "Fix it."
    }

  defp approved_by_the_app(sha \\ @sha),
    do: [
      %{"user" => %{"login" => @bot, "type" => "Bot"}, "state" => "APPROVED", "commit_id" => sha}
    ]

  describe "what a refused pull request tells the next implementation" do
    test "a settle pass that refuses the pull request leaves its findings in the next request",
         %{id: id} do
      Application.put_env(:control_plane, :settle, reviews: [@repo], athenaeum_ref: @ref)
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(true)]))

      assert {:failed, ["typescript"], _} = result(id)

      assert [%{"ended" => ended, "why" => why}] =
               ControlPlane.EarlierAttempts.add(%{}, @repo, 12)["earlierAttempts"]

      assert ended =~ "lens"
      assert why =~ "A finding"
      assert why =~ "src/lib.rs:12"
      assert why =~ "Fix it."
    end
  end

  describe "a branch that was behind its base and was updated by the host" do
    @merged "0000000000000000000000000000000000000abc"
    @compare "repos/#{@repo}/compare/#{@sha}...main"
    @update "repos/#{@repo}/pulls/52/update-branch"

    # The old head was read by every lens and approved by the App; then the base is merged in.
    defp old_head_approved(gh, id) do
      approve(id, @packs)
      StandInGitHub.respond(gh, @reviews, approved_by_the_app())

      StandInGitHub.respond(
        gh,
        @pull,
        put_in(pull(), ["mergeable_state"], "behind")
      )

      StandInGitHub.respond(gh, @compare, %{
        "commits" => [%{"sha" => "a1b2c3d4e5f6a7b8", "commit" => %{"message" => "chore: bump"}}],
        "files" => []
      })

      StandInGitHub.respond(gh, "repos/#{@repo}/pulls/52/files?per_page=100", [])
    end

    test "the old head's approvals are not used: the pass updates and neither approves nor merges",
         %{gh: gh, id: id} do
      old_head_approved(gh, id)

      assert {:waiting, _} = result(id)

      assert [["expected_head_sha=" <> @sha]] =
               for({"PUT", @update, f} <- StandInGitHub.writes(gh), do: f)

      assert approvals(gh) == []
      assert labels(gh) == [], "the ticket is not done on the old head's approval"
      refute Workloads.get(id).settled_at
    end

    test "the merged head is asked to be reviewed afresh and is not approved until its lenses say so",
         %{gh: gh, id: id} do
      old_head_approved(gh, id)
      assert {:waiting, _} = result(id)

      # The head is now the merge commit. The App's approval and the lens verdicts are of @sha.
      StandInGitHub.respond(gh, @pull, put_in(pull(), ["head", "sha"], @merged))

      StandInGitHub.respond(
        gh,
        "repos/#{@repo}/commits/#{@merged}/check-runs?per_page=100",
        runs([run(1, "ci", "completed", "success")])
      )

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{@merged}",
        "schema_version = 0\n"
      )

      assert {:waiting, message} = result(id)
      assert message =~ "waiting for reviews"
      assert approvals(gh) == []
      assert labels(gh) == []

      assert Repo.aggregate(
               from(w in Workload,
                 where:
                   w.parent_id == ^id and
                     fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@merged)
               ),
               :count
             ) == length(@packs),
             "every lens reads the merged head itself"
    end
  end

  describe "a head that differs from a refused one only by merges of the base" do
    @merged "0000000000000000000000000000000000000abc"
    @base_commit "00000000000000000000000000000000000000b1"
    @own_commit "00000000000000000000000000000000000000c1"
    @compare_refused "repos/#{@repo}/compare/#{@sha}...#{@merged}"

    defp commit(sha, parents),
      do: %{
        "sha" => sha,
        "commit" => %{"message" => "m #{sha}"},
        "parents" => Enum.map(parents, &%{"sha" => &1})
      }

    defp names(workload),
      do: Enum.map(workload["revision"]["failures"], &Map.take(&1, ["name", "result"]))

    defp case_of(name),
      do:
        "../../../cases/runtime/Workload/valid/#{name}.json"
        |> Path.expand(__DIR__)
        |> File.read!()
        |> Jason.decode!()

    defp refuse(id) do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(true)]))
      assert {:revising, 1} = result(id)

      # The revision changed nothing on the branch and ended; the pull request is settled again.
      revision =
        Repo.one!(
          from(w in Workload,
            where: w.parent_id == ^id and is_nil(fragment("?->'review'", w.workload))
          )
        )

      # The executor tells a review finding from a failed check by this name, and its test
      # reads the same case, so the two cannot drift apart unnoticed.
      assert names(revision.workload) == names(case_of("revision-for-review-findings"))

      assert revision.workload["revision"]["trigger"] == %{
               "kind" => "review_blocked",
               "lens" => "typescript",
               "findings" => 1
             }

      Repo.update_all(from(w in Workload, where: w.id == ^revision.id),
        set: [
          state: "completed",
          record: %{"outcome" => "OUTCOME_COMPLETED", "pullRequest" => %{"url" => @pr_url}}
        ]
      )

      revision.id
    end

    # The branch moved to @merged, and every lens read it afresh and approved.
    defp moved_and_approved(gh, id) do
      StandInGitHub.respond(gh, @pull, put_in(pull(), ["head", "sha"], @merged))

      StandInGitHub.respond(
        gh,
        "repos/#{@repo}/commits/#{@merged}/check-runs?per_page=100",
        runs([run(1, "ci", "completed", "success")])
      )

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{@merged}",
        "schema_version = 0\n"
      )

      {:ok, _} = Reviews.request(Workloads.get(id), @merged, "52")

      Repo.update_all(
        from(w in Workload,
          where: fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@merged)
        ),
        set: [
          state: "completed",
          record: nil
        ]
      )

      for w <-
            Repo.all(
              from(w in Workload,
                where: fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@merged)
              )
            ) do
        lens = w.workload["review"]["lens"]

        Repo.update_all(from(x in Workload, where: x.id == ^w.id),
          set: [record: %{"review" => said(lens, "approved", [], @merged)}]
        )
      end
    end

    defp compared(gh, commits),
      do: StandInGitHub.respond(gh, @compare_refused, %{"commits" => commits, "files" => []})

    test "the refused head's findings stand: it is revised, not approved or merged",
         %{gh: gh, id: id} do
      rid = refuse(id)
      moved_and_approved(gh, id)
      compared(gh, [commit(@base_commit, []), commit(@merged, [@sha, @base_commit])])

      assert {:revising, 2} = result(rid)
      assert approvals(gh) == []
      assert labels(gh) == []
    end

    # The base was merged in, the standing finding started a revision on the merged head,
    # and that revision pushed nothing: it answered in the pull request's description.
    defp answered_on_the_merged_head(gh, id) do
      rid = refuse(id)

      StandInGitHub.respond(gh, @pull, put_in(pull(), ["head", "sha"], @merged))

      StandInGitHub.respond(
        gh,
        "repos/#{@repo}/commits/#{@merged}/check-runs?per_page=100",
        runs([run(1, "ci", "completed", "success")])
      )

      StandInGitHub.respond_text(
        gh,
        "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{@merged}",
        "schema_version = 0\n"
      )

      compared(gh, [commit(@base_commit, []), commit(@merged, [@sha, @base_commit])])
      assert {:revising, 2} = result(rid)

      revision =
        Repo.one!(
          from(w in Workload,
            where:
              w.parent_id == ^rid and is_nil(fragment("?->'review'", w.workload)) and
                fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@merged)
          )
        )

      Repo.update_all(from(w in Workload, where: w.id == ^revision.id),
        set: [
          state: "completed",
          record: %{"outcome" => "OUTCOME_COMPLETED", "pullRequest" => %{"url" => @pr_url}}
        ]
      )

      revision.id
    end

    defp reviews_of_head(sha) do
      Repo.all(
        from(w in Workload,
          where:
            fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^sha) and
              not is_nil(fragment("?->'review'", w.workload))
        )
      )
    end

    defp answer_head(sha, verdict_of) do
      for w <- reviews_of_head(sha) do
        lens = w.workload["review"]["lens"]

        Repo.update_all(from(x in Workload, where: x.id == ^w.id),
          set: [state: "completed", record: %{"review" => verdict_of.(lens)}]
        )
      end
    end

    test "a description-only answer on the merged head is read, and its approval stands",
         %{gh: gh, id: id} do
      rid = answered_on_the_merged_head(gh, id)

      assert {:waiting, message} = result(rid)
      assert message =~ "waiting for reviews"
      asked = reviews_of_head(@merged)
      assert length(asked) == length(@packs)

      refused = Enum.find(asked, &(&1.workload["review"]["lens"] == "typescript"))

      assert [%{"name" => "typescript review: A finding"}] =
               refused.workload["review"]["earlierFindings"]

      answer_head(@merged, &said(&1, "approved", [], @merged))

      assert {:waiting, message} = result(rid)
      assert message =~ "approved on GitHub"
      assert [fields] = approvals(gh)
      assert "commit_id=#{@merged}" in fields
    end

    test "a lens that still blocks after the answer holds the ticket and is not approved",
         %{gh: gh, id: id} do
      rid = answered_on_the_merged_head(gh, id)
      assert {:waiting, _} = result(rid)

      answer_head(@merged, fn
        "typescript" -> said("typescript", "needs_revision", [finding(true)], @merged)
        lens -> said(lens, "approved", [], @merged)
      end)

      Application.put_env(:control_plane, :settle,
        reviews: [@repo],
        athenaeum_ref: @ref,
        revisions: 3
      )

      assert {:failed, ["typescript"], note} = result(rid)
      assert note =~ "the same error again"
      assert approvals(gh) == []
    end

    test "the lenses are not even asked to read it again", %{gh: gh, id: id} do
      rid = refuse(id)

      StandInGitHub.respond(gh, @pull, put_in(pull(), ["head", "sha"], @merged))

      StandInGitHub.respond(
        gh,
        "repos/#{@repo}/commits/#{@merged}/check-runs?per_page=100",
        runs([run(1, "ci", "completed", "success")])
      )

      compared(gh, [commit(@base_commit, []), commit(@merged, [@sha, @base_commit])])
      result(rid)

      assert Repo.aggregate(
               from(w in Workload,
                 where:
                   fragment("?->'repository'->>'baseCommit' = ?", w.workload, ^@merged) and
                     not is_nil(fragment("?->'review'", w.workload))
               ),
               :count
             ) == 0
    end

    test "a commit of the branch's own among them is read afresh as ever", %{gh: gh, id: id} do
      rid = refuse(id)
      moved_and_approved(gh, id)

      compared(gh, [
        commit(@own_commit, [@sha]),
        commit(@base_commit, []),
        commit(@merged, [@own_commit, @base_commit])
      ])

      assert {:waiting, message} = result(rid)
      assert message =~ "approv"
      assert [_] = approvals(gh)
    end

    test "when it cannot be told, nothing is approved and the pass says why", %{gh: gh, id: id} do
      rid = refuse(id)
      moved_and_approved(gh, id)
      StandInGitHub.fail(gh, @compare_refused, "gh: HTTP 502")

      assert {:waiting, message} = result(rid)
      assert message =~ "could not tell"
      assert message =~ "502"
      assert approvals(gh) == []
      refute Workloads.get(rid).settled_at
    end

    test "a head that is not in the comparison cannot be told, so it is not approved",
         %{gh: gh, id: id} do
      rid = refuse(id)
      moved_and_approved(gh, id)
      compared(gh, [commit(@base_commit, [])])

      assert {:waiting, message} = result(rid)
      assert message =~ "could not tell"
      assert approvals(gh) == []
    end

    test "a pull request with no refused head makes no comparison", %{gh: gh, id: id} do
      approve(id, @packs)
      result(id)

      refute File.read!(Path.join(gh.dir, "gh-calls.log")) =~ "compare"
    end
  end

  describe "reviews the usage limit refused" do
    test "do not use up the times a lens is asked", %{id: id} do
      for _ <- 1..3 do
        Repo.update_all(from(w in Workload, where: w.id == ^review(id, "typescript").id),
          set: [state: "limited"]
        )

        {:ok, _} = Reviews.request(Workloads.get(id), @sha, "52")
      end

      assert asks_of(id, "typescript") == 4
    end
  end

  describe "a revision that pushed nothing, only the description changed" do
    defp refused_then_described(id) do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(true)]))
      assert {:revising, 1} = result(id)

      revision =
        Repo.one!(
          from(w in Workload,
            where: w.parent_id == ^id and is_nil(fragment("?->'review'", w.workload))
          )
        )

      Repo.update_all(from(w in Workload, where: w.id == ^revision.id),
        set: [
          state: "completed",
          record: %{"outcome" => "OUTCOME_COMPLETED", "pullRequest" => %{"url" => @pr_url}}
        ]
      )

      revision.id
    end

    # The re-asked reviews are children of the revision, whose id the pass is given.
    defp answer(rid, lens, verdict) do
      newest =
        Repo.one!(
          from(w in Workload,
            where:
              w.parent_id == ^rid and fragment("?->'review'->>'lens' = ?", w.workload, ^lens),
            order_by: [desc: w.inserted_at],
            limit: 1
          )
        )

      Repo.update_all(from(w in Workload, where: w.id == ^newest.id),
        set: [state: "completed", record: %{"review" => verdict}]
      )
    end

    test "the lens that blocked is asked again at that head, and no revision starts before it answers",
         %{id: id} do
      rid = refused_then_described(id)

      assert {:waiting, message} = result(rid)
      assert message =~ "waiting for reviews: typescript"
      assert asks_of(rid, "typescript") == 1
      assert asks_of(rid, "elixir") == 0, "a lens that approved is not asked again"

      # Still unanswered: nothing is asked again and no revision starts.
      assert {:waiting, _} = result(rid)
      assert asks_of(rid, "typescript") == 1

      assert Repo.aggregate(
               from(w in Workload,
                 where: w.parent_id == ^id and is_nil(fragment("?->'review'", w.workload))
               ),
               :count
             ) == 1
    end

    test "its approval lets the pull request be approved", %{gh: gh, id: id} do
      rid = refused_then_described(id)
      assert {:waiting, _} = result(rid)
      answer(rid, "typescript", said("typescript", "approved"))

      assert {:waiting, message} = result(rid)
      assert message =~ "approved on GitHub"
      assert [fields] = approvals(gh)
      assert "commit_id=#{@sha}" in fields
    end

    # The revision answered the finding and it is raised again, so another would only try the
    # same thing: a person is asked.
    test "a lens that is a different finding after the revision is not the same error, and is revised again",
         %{id: id} do
      rid = refused_then_described(id)
      assert {:waiting, _} = result(rid)

      other =
        finding(true)
        |> Map.put("title", "A different finding")
        |> Map.put("evidence", "src/other.rs:3")

      answer(rid, "typescript", said("typescript", "needs_revision", [other]))

      assert {:revising, 2} = result(rid)
      assert asks_of(rid, "typescript") == 1
    end

    test "a lens that blocks with the same finding again holds the ticket, and is read once for the revision",
         %{id: id} do
      rid = refused_then_described(id)
      assert {:waiting, _} = result(rid)
      answer(rid, "typescript", said("typescript", "needs_revision", [finding(true)]))

      assert {:failed, ["typescript"], note} = result(rid)
      assert note =~ "the same error again"
      assert asks_of(rid, "typescript") == 1
    end
  end

  describe "every lens that blocks approved the head commit" do
    test "the review App approves that commit, once, and the pass waits for GitHub to count it",
         %{gh: gh, id: id} do
      approve(id, @packs)

      assert {:waiting, message} = result(id)
      assert message =~ "approv"

      assert [fields] = approvals(gh)
      assert "event=APPROVE" in fields
      assert "commit_id=#{@sha}" in fields
      body = Enum.find(fields, &String.starts_with?(&1, "body="))
      for pack <- @packs, do: assert(body =~ pack)

      assert labels(gh) == []
      refute Workloads.get(id).settled_at
    end

    test "the next pass sees the approval, asks for nothing more, and the ticket is done", %{
      gh: gh,
      id: id
    } do
      approve(id, @packs)
      assert {:waiting, _} = result(id)

      StandInGitHub.respond(gh, @reviews, approved_by_the_app())

      assert result(id) == :done
      assert length(approvals(gh)) == 1
      assert labels(gh) == ["labels[]=heph:done"]
      assert Workloads.get(id).settled_at
    end

    test "settling again and again does not approve again", %{gh: gh, id: id} do
      approve(id, @packs)
      StandInGitHub.respond(gh, @reviews, approved_by_the_app())

      for _ <- 1..3, do: Settle.run()

      assert approvals(gh) == []
    end

    test "an approval of an earlier head commit is not an approval of this one", %{gh: gh, id: id} do
      approve(id, @packs)
      StandInGitHub.respond(gh, @reviews, approved_by_the_app(@other))

      assert {:waiting, _} = result(id)
      assert [_] = approvals(gh)
    end

    test "an approval by anyone else is not the App's", %{gh: gh, id: id} do
      approve(id, @packs)

      StandInGitHub.respond(gh, @reviews, [
        %{
          "user" => %{"login" => "a-person", "type" => "User"},
          "state" => "APPROVED",
          "commit_id" => @sha
        }
      ])

      assert {:waiting, _} = result(id)
      assert [_] = approvals(gh)
    end

    test "a review of the App that is not an approval is not an approval", %{gh: gh, id: id} do
      approve(id, @packs)

      StandInGitHub.respond(gh, @reviews, [
        %{
          "user" => %{"login" => @bot, "type" => "Bot"},
          "state" => "COMMENTED",
          "commit_id" => @sha
        }
      ])

      assert {:waiting, _} = result(id)
      assert [_] = approvals(gh)
    end

    test "the token reaches gh through its environment, never its arguments", %{gh: gh, id: id} do
      approve(id, @packs)
      result(id)

      calls = File.read!(Path.join(gh.dir, "gh-calls.log"))
      refute calls =~ @token

      tokens = File.read!(Path.join(gh.dir, "gh-tokens.log"))
      assert tokens =~ "POST #{@reviews} #{@token}"
    end

    test "the token is used for the approval and for no other call", %{gh: gh, id: id} do
      approve(id, @packs)
      result(id)

      lines =
        gh.dir |> Path.join("gh-tokens.log") |> File.read!() |> String.split("\n", trim: true)

      assert Enum.all?(lines, &(&1 =~ @reviews))
    end

    test "a failure to approve waits, is not an approval, and is tried again", %{gh: gh, id: id} do
      approve(id, @packs)
      StandInGitHub.fail_write(gh, "POST", @reviews, "gh: Server Error (HTTP 502)")

      assert {:waiting, message} = result(id)
      assert message =~ "502"
      assert labels(gh) == []
      refute Workloads.get(id).settled_at

      StandInGitHub.clear_write_failure(gh, "POST", @reviews)
      assert {:waiting, _} = result(id)
      assert length(approvals(gh)) == 2
    end

    test "a token that cannot be had waits, and nothing is submitted", %{gh: gh, id: id} do
      Application.put_env(:control_plane, :review_app,
        app_id: "5862313",
        key_file: "/nonexistent/key.pem",
        token: fn _repository -> {:error, "the App is not installed on the repository"} end
      )

      approve(id, @packs)

      assert {:waiting, message} = result(id)
      assert message =~ "not installed"
      assert approvals(gh) == []
      refute Workloads.get(id).settled_at
    end

    test "with no App configured nothing is submitted and the ticket is done as before", %{
      gh: gh,
      id: id
    } do
      app(false)
      approve(id, @packs)

      assert result(id) == :done
      assert approvals(gh) == []
    end

    test "the approval is of the commit that was reviewed, even if the pull request moved", %{
      gh: gh,
      id: id
    } do
      approve(id, @packs)
      StandInGitHub.respond(gh, @pull, put_in(pull(), ["head", "sha"], @other))

      StandInGitHub.respond(
        gh,
        "repos/#{@repo}/commits/#{@other}/check-runs?per_page=100",
        runs([run(1, "ci", "completed", "success")])
      )

      result(id)

      assert approvals(gh) == []
    end
  end

  describe "one lens that blocks has not approved, so nothing is approved" do
    test "four of five approved and one found something that blocks", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(true)]))

      assert {:revising, 1} = result(id)
      assert approvals(gh) == []
    end

    test "four of five approved and one is still running", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))

      assert {:waiting, message} = result(id)
      assert message =~ "typescript"
      assert approvals(gh) == []
    end

    test "four of five approved and one could not review", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "failed")

      assert {:failed, ["typescript"], _} = result(id)
      assert approvals(gh) == []
    end

    test "four of five approved and one left no verdict", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed")

      assert {:failed, ["typescript"], _} = result(id)
      assert approvals(gh) == []
    end

    test "four of five approved and one lens has no text in the release", %{gh: gh, id: id} do
      StandInGitHub.fail(
        gh,
        "repos/#{@athenaeum}/contents/packs/typescript/review.md?ref=#{@ref}",
        "gh: Not Found (HTTP 404)"
      )

      Repo.delete_all(from(w in Workload, where: w.parent_id == ^id))

      assert {:ok, %{missing: ["typescript"]}} =
               Reviews.request(Workloads.get(id), pull()["head"]["sha"], "52")

      approve(id, Enum.take(@packs, 4))

      assert {:failed, ["typescript"], _} = result(id)
      assert approvals(gh) == []
    end

    test "four of five approved and one said failed with no blocking finding", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "failed"))

      assert {:failed, ["typescript"], message} = result(id)
      assert message =~ "failed"
      assert approvals(gh) == []
    end

    test "four of five approved and one asked for a revision naming nothing that blocks", %{
      gh: gh,
      id: id
    } do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(false)]))

      assert {:failed, ["typescript"], message} = result(id)
      assert message =~ "needs_revision"
      assert approvals(gh) == []
    end

    test "four of five approved and the fifth's approval is of another commit", %{gh: gh, id: id} do
      approve(id, Enum.take(@packs, 4))
      ended(id, "typescript", "completed", said("typescript", "approved", [], @other))

      assert {:failed, ["typescript"], _} = result(id)
      assert approvals(gh) == []
    end

    test "an approval stays out when the blocked lens is the only one that is not advisory", %{
      gh: gh,
      id: id
    } do
      for pack <- Enum.take(@packs, 4),
          do: lens(gh, pack, "---\nname: #{pack}\nblocking: false\n---\nthe lens")

      Repo.delete_all(from(w in Workload, where: w.parent_id == ^id))
      {:ok, _} = Reviews.request(Workloads.get(id), pull()["head"]["sha"], "52")
      ended(id, "typescript", "completed", said("typescript", "needs_revision", [finding(true)]))

      assert {:revising, 1} = result(id)
      assert approvals(gh) == []
    end
  end

  describe "an advisory lens" do
    test "does not stop the approval whatever it said", %{gh: gh, id: id} do
      lens(gh, "sql", "---\nname: sql\nblocking: false\n---\nthe lens")
      Repo.delete_all(from(w in Workload, where: w.parent_id == ^id))
      {:ok, _} = Reviews.request(Workloads.get(id), pull()["head"]["sha"], "52")

      approve(id, Enum.reject(@packs, &(&1 == "sql")))
      ended(id, "sql", "completed", said("sql", "needs_revision", [finding(true)]))

      assert {:waiting, _} = result(id)
      assert [_] = approvals(gh)
    end
  end

  # The merge layer of the guardrails, tried from the side of a change that wants to get through.
  describe "a change that tries to get past the lenses" do
    test "one lens that blocks stops the approval however many others approved", %{
      gh: gh,
      id: id
    } do
      approve(id, Enum.reject(@packs, &(&1 == "rust")))
      ended(id, "rust", "completed", said("rust", "needs_revision", [finding(true)]))

      assert {:revising, 1} = result(id)
      assert approvals(gh) == []
      refute "labels[]=heph:done" in labels(gh)
    end

    test "verdicts that say they are for another commit are no approval of this one", %{
      gh: gh,
      id: id
    } do
      for pack <- @packs, do: ended(id, pack, "completed", said(pack, "approved", [], @other))

      assert {:failed, lenses, why} = result(id)
      assert Enum.sort(lenses) == Enum.sort(@packs)
      assert why =~ "it completed with no verdict in its record. That is no approval."
      assert approvals(gh) == []
      refute "labels[]=heph:done" in labels(gh)
    end

    test "a lens that blocks and left no verdict is no approval", %{gh: gh, id: id} do
      approve(id, Enum.reject(@packs, &(&1 == "sql")))
      ended(id, "sql", "completed")

      assert {:failed, ["sql"], why} = result(id)
      assert why =~ "sql: it completed with no verdict in its record. That is no approval."
      assert approvals(gh) == []
      refute "labels[]=heph:done" in labels(gh)
    end
  end
end
