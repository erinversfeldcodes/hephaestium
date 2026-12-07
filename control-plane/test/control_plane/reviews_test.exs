defmodule ControlPlane.ReviewsTest do
  use ControlPlane.DataCase
  use Oban.Testing, repo: ControlPlane.Repo

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.Jobs.RunWorkload
  alias ControlPlane.{Events, Reviews, Settle, StandInGitHub, Tickets, Workloads}
  alias ControlPlane.Workload

  @repo "erinversfeldcodes/gazebolang"
  @athenaeum "erinversfeldcodes/athenaeum"
  @ref "v0.17.0"
  @pr_url "https://github.com/#{@repo}/pull/52"
  @sha "f6f2dc5f9df5fb32ff2a5c36ebee4e3bc9e159d5"
  @pull "repos/#{@repo}/pulls/52"
  @rules "repos/#{@repo}/rules/branches/main"
  @runs "repos/#{@repo}/commits/#{@sha}/check-runs?per_page=100"
  @files "repos/#{@repo}/pulls/52/files"
  @manifest "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{@sha}"
  @manifest_text "schema_version = 0\n\n[components.core]\nroot = \".\"\npaths = [\"**\"]\npack = \"rust\"\n"
  @plan %{
    "lenses" => [
      %{"pack" => "elixir", "components" => ["web"]},
      %{"pack" => "rust", "components" => ["core"]}
    ],
    "unpacked" => [],
    "unowned" => []
  }

  setup do
    dir = Path.join(System.tmp_dir!(), "cp-reviews-#{System.unique_integer([:positive])}")
    gh = StandInGitHub.install(dir)
    previous = Application.get_env(:control_plane, :intake)
    previous_settle = Application.get_env(:control_plane, :settle)

    Application.put_env(:control_plane, :intake, gh: gh.gh, heph: gh.heph, repositories: [])
    Application.put_env(:control_plane, :settle, reviews: [@repo], athenaeum_ref: @ref)

    on_exit(fn ->
      Application.put_env(:control_plane, :intake, previous)
      Application.put_env(:control_plane, :settle, previous_settle)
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

    StandInGitHub.respond(gh, @files, [
      %{"filename" => "web/lib/a.ex"},
      %{"filename" => "core/src/lib.rs"}
    ])

    StandInGitHub.respond_text(gh, @manifest, @manifest_text)
    StandInGitHub.heph_lenses(gh, @plan)
    lens(gh, "rust", "the rust lens")
    lens(gh, "elixir", "the elixir lens")

    StandInGitHub.respond(gh, "repos/#{@athenaeum}/contents/packs?ref=#{@ref}", [
      %{"name" => "elixir", "type" => "dir"},
      %{"name" => "rust", "type" => "dir"}
    ])

    %{gh: gh, id: id}
  end

  defp lens(gh, pack, text),
    do:
      StandInGitHub.respond_text(
        gh,
        "repos/#{@athenaeum}/contents/packs/#{pack}/review.md?ref=#{@ref}",
        text
      )

  defp pull(sha \\ @sha),
    do: %{
      "state" => "open",
      "merged" => false,
      "head" => %{"sha" => sha, "ref" => "heph/12-x"},
      "base" => %{"ref" => "main"}
    }

  defp run(id, name, status, conclusion),
    do: %{"id" => id, "name" => name, "status" => status, "conclusion" => conclusion}

  defp runs(list), do: %{"total_count" => length(list), "check_runs" => list}

  defp reviews_of(id) do
    Repo.all(
      from(w in Workload,
        where: w.parent_id == ^id and fragment("?->'review' IS NOT NULL", w.workload),
        order_by: [asc: w.inserted_at]
      )
    )
  end

  defp lenses_of(list), do: list |> Enum.map(& &1.workload["review"]["lens"]) |> Enum.sort()

  defp request(id) do
    workload = Workloads.get(id)
    Reviews.request(workload, pull()["head"]["sha"], "52")
  end

  test "each lens the change needs gets a review workload at the head commit", %{id: id} do
    assert {:ok, %{requested: ["elixir", "rust"]}} = request(id)

    reviews = reviews_of(id)
    assert lenses_of(reviews) == ["elixir", "rust"]

    rust = Enum.find(reviews, &(&1.workload["review"]["lens"] == "rust"))
    assert rust.workload["review"]["lensDocument"] == "the rust lens"
    assert rust.workload["review"]["pullRequestNumber"] == "52"
    assert rust.workload["review"]["pullRequestUrl"] == @pr_url
    assert rust.workload["repository"]["baseCommit"] == @sha
    refute Map.has_key?(rust.workload, "revision")
    assert rust.workload["id"] == rust.id
    assert rust.id != id
    assert rust.parent_id == id
    assert rust.state == "queued"
    assert_enqueued(worker: RunWorkload, args: %{workload_id: rust.id})
  end

  describe "the gate results a reviewer is given" do
    defp keep_gates(id, commit) do
      Workloads.keep_record(id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "pullRequest" => %{"url" => @pr_url, "commit" => commit},
        "gates" => [
          %{"name" => "format", "result" => %{"outcome" => "passed"}, "output" => ""},
          %{"name" => "test", "result" => %{"outcome" => "failed", "exit_code" => 1}, "output" => "1 test failed", "omittedLines" => 3},
          %{"name" => "stack", "result" => %{"outcome" => "skipped", "reason" => "no docker"}}
        ]
      })
    end

    test "are what the run that pushed this commit ran, each with its outcome and what it printed", %{id: id} do
      keep_gates(id, @sha)
      {:ok, _} = request(id)

      for review <- reviews_of(id) do
        assert review.workload["review"]["gateResults"] == [
                 %{"name" => "format", "outcome" => "passed", "output" => ""},
                 %{"name" => "test", "outcome" => "failed", "output" => "1 test failed"},
                 %{"name" => "stack", "outcome" => "skipped", "output" => ""}
               ]
      end
    end

    test "are not given for a commit that run did not push, which its gates did not read", %{id: id} do
      keep_gates(id, String.duplicate("b", 40))
      {:ok, _} = request(id)

      for review <- reviews_of(id), do: refute(Map.has_key?(review.workload["review"], "gateResults"))
    end

    test "are left out when the run kept no gates, so the reviewer is told none were supplied", %{id: id} do
      {:ok, _} = request(id)

      for review <- reviews_of(id), do: refute(Map.has_key?(review.workload["review"], "gateResults"))
    end
  end

  test "the changed files and the manifest at the head commit are what heph is asked about", %{
    gh: gh,
    id: id
  } do
    {:ok, _} = request(id)

    assert [call] = StandInGitHub.heph_calls(gh)
    assert call =~ "lenses --manifest "
    assert call =~ "--changed web/lib/a.ex"
    assert call =~ "--changed core/src/lib.rs"
    assert StandInGitHub.manifest_seen(gh) == {:ok, @manifest_text}
  end

  test "a lens is read from the pinned Athenaeum release, as raw text", %{gh: gh, id: id} do
    {:ok, _} = request(id)

    calls = StandInGitHub.gh_calls(gh)

    assert Enum.any?(
             calls,
             &(&1 =~ "repos/#{@athenaeum}/contents/packs/rust/review.md?ref=#{@ref}")
           )

    assert {:ok, headers} = File.read(Path.join(gh.dir, "gh-headers.log"))
    assert headers =~ "application/vnd.github.raw"
  end

  test "asking again at the same head asks for nothing more", %{id: id} do
    {:ok, %{requested: first}} = request(id)
    {:ok, second} = request(id)

    assert length(first) == 2
    assert second.requested == []
    assert second.existing == ["elixir", "rust"]
    assert length(reviews_of(id)) == 2
  end

  test "a lens that was missing and is found later is asked for beside the one that exists", %{
    gh: gh,
    id: id
  } do
    path = "repos/#{@athenaeum}/contents/packs/elixir/review.md?ref=#{@ref}"
    StandInGitHub.fail(gh, path, "gh: Not Found (HTTP 404)")
    {:ok, %{requested: ["rust"]}} = request(id)

    File.rm!(Path.join(gh.dir, "data/#{String.replace(path, ~r{[/?=&:%]}, "_")}.err"))
    lens(gh, "elixir", "the elixir lens")

    assert {:ok, result} = request(id)

    assert result.requested == ["elixir"]
    assert result.existing == ["rust"]
    assert lenses_of(reviews_of(id)) == ["elixir", "rust"]
  end

  test "a review of a revision's pull request is not itself a revision", %{id: id} do
    revision = %{
      "pullRequestNumber" => "52",
      "pullRequestUrl" => @pr_url,
      "branch" => "heph/12-x",
      "attempt" => 1,
      "failures" => [%{"name" => "ci", "result" => "failure", "excerpt" => "x"}]
    }

    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [workload: Map.put(Workloads.get(id).workload, "revision", revision)]
    )

    {:ok, _} = request(id)

    for review <- reviews_of(id), do: refute(Map.has_key?(review.workload, "revision"))
    assert length(reviews_of(id)) == 2
  end

  test "a review keeps the release it read, whatever the setting becomes", %{id: id} do
    {:ok, _} = request(id)
    Application.put_env(:control_plane, :settle, reviews: [@repo], athenaeum_ref: "v9.9.9")

    for review <- reviews_of(id) do
      assert review.provenance["athenaeumRef"] == @ref
    end
  end

  test "an empty release name is no release", %{id: id} do
    Application.put_env(:control_plane, :settle, reviews: [@repo], athenaeum_ref: "")

    assert {:error, message} = request(id)

    assert message =~ "HEPH_ATHENAEUM_REF"
    assert reviews_of(id) == []
  end

  describe "a lens that could not review" do
    # The newest review of a lens ends as `state`, with this record.
    defp end_review(id, lens, state, record \\ %{}) do
      review =
        id
        |> reviews_of()
        |> Enum.filter(&(&1.workload["review"]["lens"] == lens))
        |> List.last()

      Repo.update_all(from(w in Workload, where: w.id == ^review.id),
        set: [state: state, record: record]
      )
    end

    defp of_lens(id, lens),
      do: Enum.filter(reviews_of(id), &(&1.workload["review"]["lens"] == lens))

    test "is asked again for the same commit", %{id: id} do
      {:ok, _} = request(id)
      end_review(id, "rust", "failed")

      assert {:ok, %{requested: ["rust"], existing: ["elixir"]}} = request(id)

      assert [first, second] = of_lens(id, "rust")
      assert first.workload["repository"]["baseCommit"] == @sha
      assert second.workload["repository"]["baseCommit"] == @sha
      assert length(of_lens(id, "elixir")) == 1
    end

    test "is asked again whichever way it ended without a verdict", %{id: id} do
      {:ok, _} = request(id)

      for state <- ["timed_out", "blocked"] do
        end_review(id, "rust", state)
        assert {:ok, %{requested: ["rust"]}} = request(id)
      end

      assert length(of_lens(id, "rust")) == 3
    end

    test "is asked again when it completed and left no verdict", %{id: id} do
      {:ok, _} = request(id)
      end_review(id, "rust", "completed", %{"outcome" => "OUTCOME_COMPLETED"})

      assert {:ok, %{requested: ["rust"]}} = request(id)
    end

    test "is not asked again once a verdict was given", %{id: id} do
      {:ok, _} = request(id)

      for kind <- ["approved", "needs_revision", "failed"] do
        said = %{"lens" => "rust", "commit" => @sha, "verdict" => kind, "findings" => []}
        end_review(id, "rust", "completed", %{"review" => said})
        assert {:ok, %{requested: []}} = request(id)
      end

      assert length(of_lens(id, "rust")) == 1
    end

    test "is asked at most twice more at one commit, and then left", %{id: id} do
      {:ok, _} = request(id)

      for _ <- 1..2 do
        end_review(id, "rust", "failed")
        assert {:ok, %{requested: ["rust"]}} = request(id)
      end

      end_review(id, "rust", "failed")
      assert {:ok, %{requested: [], existing: existing}} = request(id)
      assert "rust" in existing
      assert length(of_lens(id, "rust")) == 3
    end

    test "is asked again when the ticket is resumed, with the bound counted afresh", %{id: id} do
      {:ok, _} = request(id)

      for _ <- 1..2 do
        end_review(id, "rust", "failed")
        {:ok, _} = request(id)
      end

      end_review(id, "rust", "failed")
      assert {:ok, %{requested: []}} = request(id)

      :ok =
        Workloads.resume(
          Workloads.get(id),
          DateTime.utc_now(),
          Workloads.get(id).workload["ticket"]
        )

      assert {:ok, %{requested: ["rust"]}} = request(id)
      assert length(of_lens(id, "rust")) == 4
    end

    test "a lens that approved is left alone when the ticket is resumed", %{id: id} do
      {:ok, _} = request(id)
      said = %{"lens" => "rust", "commit" => @sha, "verdict" => "approved", "findings" => []}
      end_review(id, "rust", "completed", %{"review" => said})
      end_review(id, "elixir", "failed")

      :ok =
        Workloads.resume(
          Workloads.get(id),
          DateTime.utc_now(),
          Workloads.get(id).workload["ticket"]
        )

      assert {:ok, %{requested: ["elixir"]}} = request(id)
    end
  end

  test "a new head commit is a new review, and the old ones stay", %{gh: gh, id: id} do
    {:ok, _} = request(id)
    other = String.duplicate("b", 40)

    StandInGitHub.respond(
      gh,
      "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{other}",
      @manifest_text
    )

    assert {:ok, %{requested: ["elixir", "rust"]}} =
             Reviews.request(Workloads.get(id), pull(other)["head"]["sha"], "52")

    reviews = reviews_of(id)
    assert length(reviews) == 4

    assert reviews
           |> Enum.map(& &1.workload["repository"]["baseCommit"])
           |> Enum.uniq()
           |> length() == 2
  end

  test "a review of a revised head is given the earlier blocking findings of its own lens only",
       %{gh: gh, id: id} do
    {:ok, _} = request(id)

    finding = %{
      "severity" => "high",
      "title" => "unwrap on input",
      "evidence" => "EVIDENCE-RUST",
      "revision" => "return an error",
      "blocking" => true
    }

    said = %{
      "lens" => "rust",
      "commit" => @sha,
      "verdict" => "needs_revision",
      "findings" => [finding]
    }

    end_review(id, "rust", "completed", %{"review" => said})

    other = String.duplicate("b", 40)

    StandInGitHub.respond(
      gh,
      "repos/#{@repo}/contents/.athenaeum/manifest.toml?ref=#{other}",
      @manifest_text
    )

    assert {:ok, %{requested: ["elixir", "rust"]}} =
             Reviews.request(Workloads.get(id), other, "52")

    [first, second] = of_lens(id, "rust")
    refute Map.has_key?(first.workload["review"], "earlierFindings")

    assert [%{"name" => "rust review: unwrap on input", "excerpt" => excerpt}] =
             second.workload["review"]["earlierFindings"]

    assert excerpt =~ "EVIDENCE-RUST"

    [elixir_first, elixir_second] = of_lens(id, "elixir")
    refute Map.has_key?(elixir_first.workload["review"], "earlierFindings")
    refute Map.has_key?(elixir_second.workload["review"], "earlierFindings")
  end

  test "a lens that cannot be found is said, and the others are still asked for", %{
    gh: gh,
    id: id
  } do
    StandInGitHub.fail(
      gh,
      "repos/#{@athenaeum}/contents/packs/elixir/review.md?ref=#{@ref}",
      "gh: Not Found (HTTP 404)"
    )

    assert {:ok, result} = request(id)

    assert result.requested == ["rust"]
    assert result.missing == ["elixir"]
    assert lenses_of(reviews_of(id)) == ["rust"]
  end

  test "a lens that could not be read for another reason is an error, and nothing is asked for",
       %{
         gh: gh,
         id: id
       } do
    StandInGitHub.fail(
      gh,
      "repos/#{@athenaeum}/contents/packs/elixir/review.md?ref=#{@ref}",
      "gh: Bad Gateway (HTTP 502)"
    )

    assert {:error, message} = request(id)

    assert message =~ "elixir"
    assert message =~ "502"
    assert reviews_of(id) == []
  end

  test "what no lens will look at is reported and no review is made for it", %{gh: gh, id: id} do
    StandInGitHub.heph_lenses(gh, %{
      "lenses" => [],
      "unpacked" => ["docs"],
      "unowned" => ["Makefile"]
    })

    assert {:ok, result} = request(id)

    assert result.requested == []
    assert result.unpacked == ["docs"]
    assert result.unowned == ["Makefile"]
    assert reviews_of(id) == []
  end

  test "when heph cannot say which lenses, nothing is asked for and it is an error", %{
    gh: gh,
    id: id
  } do
    StandInGitHub.heph_lenses_fails(gh, "heph: the manifest is not valid")

    assert {:error, message} = request(id)

    assert message =~ "the manifest is not valid"
    assert reviews_of(id) == []
  end

  test "when the changed files cannot be read, nothing is asked for", %{gh: gh, id: id} do
    StandInGitHub.fail(gh, @files, "gh: HTTP 502")

    assert {:error, message} = request(id)

    assert message =~ "502"
    assert reviews_of(id) == []
  end

  test "when the manifest cannot be read, nothing is asked for", %{gh: gh, id: id} do
    StandInGitHub.fail(gh, @manifest, "gh: Not Found (HTTP 404)")

    assert {:error, message} = request(id)

    assert message =~ "manifest"
    assert reviews_of(id) == []
  end

  describe "in settling" do
    defp result(id), do: Enum.find(Settle.run(), &(&1.workload_id == id)).result

    test "a pull request whose checks are green is reviewed, and the ticket waits for the verdicts",
         %{id: id} do
      assert {:waiting, message} = result(id)

      assert message =~ "elixir" and message =~ "rust"
      assert lenses_of(reviews_of(id)) == ["elixir", "rust"]
      refute Workloads.get(id).settled_at
    end

    test "nothing is asked for when the repository has not opted in", %{gh: gh, id: id} do
      Application.put_env(:control_plane, :settle, athenaeum_ref: @ref)

      assert result(id) == :done

      assert reviews_of(id) == []
      assert StandInGitHub.heph_calls(gh) == []
    end

    test "nothing is asked for when no Athenaeum release is named", %{id: id} do
      Application.put_env(:control_plane, :settle, reviews: [@repo])

      assert {:waiting, message} = result(id)

      assert message =~ "HEPH_ATHENAEUM_REF"
      assert reviews_of(id) == []
      refute Workloads.get(id).settled_at
    end

    test "nothing is merged while the reviews that were asked for have not said", %{
      gh: gh,
      id: id
    } do
      Application.put_env(:control_plane, :settle,
        reviews: [@repo],
        athenaeum_ref: @ref,
        automerge: [@repo]
      )

      StandInGitHub.respond(gh, @pull, Map.put(pull(), "mergeable_state", "clean"))

      assert {:waiting, _} = result(id)

      refute Enum.any?(StandInGitHub.writes(gh), fn {method, _, _} -> method == "PUT" end)
      assert length(reviews_of(id)) == 2
    end

    test "checks that are not green ask for no review", %{gh: gh, id: id} do
      StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "completed", "failure")]))

      assert result(id) == {:failed, ["ci"]}

      assert reviews_of(id) == []
    end

    test "checks still running ask for no review", %{gh: gh, id: id} do
      StandInGitHub.respond(gh, @rules, [
        %{
          "type" => "required_status_checks",
          "parameters" => %{"required_status_checks" => [%{"context" => "ci"}]}
        }
      ])

      StandInGitHub.respond(gh, @runs, runs([run(1, "ci", "in_progress", nil)]))

      assert {:waiting, _} = result(id)

      assert reviews_of(id) == []
    end

    test "when the lenses cannot be worked out the ticket waits and is not done", %{
      gh: gh,
      id: id
    } do
      StandInGitHub.heph_lenses_fails(gh, "heph: the manifest is not valid")

      assert {:waiting, message} = result(id)

      assert message =~ "reviews"
      refute Workloads.get(id).settled_at
      assert StandInGitHub.writes(gh) == []
    end
  end

  describe "a review workload and its ticket" do
    setup %{gh: gh, id: id} do
      {:ok, _} = request(id)
      review = hd(reviews_of(id))
      %{review: Workloads.get(review.id), gh: gh}
    end

    test "starting one does not touch the ticket", %{review: review, gh: gh} do
      assert Tickets.started(review) == :ok
      assert StandInGitHub.writes(gh) == []
    end

    test "ending one, however it ended, does not touch the ticket: only the pull request hears of it",
         %{review: review, gh: gh} do
      for state <- ["completed", "failed", "timed_out", "blocked", "cancelled"] do
        assert Tickets.ended(%{review | state: state}) == :ok
      end

      # No label and no comment on the ticket (issue 12). What a review found goes on the
      # pull request (52), which is the same API's issue 52, as a comment and nothing else.
      for {method, endpoint, _fields} <- StandInGitHub.writes(gh) do
        refute endpoint =~ "issues/12", "#{method} #{endpoint}"
        assert {method, endpoint} == {"POST", "repos/#{@repo}/issues/52/comments"}
      end
    end

    test "a review that completed is not a pull request awaiting settlement", %{review: review} do
      Workloads.keep_record(review.id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "review" => %{"verdict" => "approved"}
      })

      Repo.update_all(from(w in Workload, where: w.id == ^review.id), set: [state: "completed"])

      refute Enum.any?(Workloads.awaiting_settlement(), &(&1.id == review.id))
    end

    test "requesting reviews does not settle the workload it reviews", %{id: id} do
      refute Workloads.get(id).settled_at
    end
  end
end
