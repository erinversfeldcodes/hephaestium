defmodule ControlPlane.WorkloadViewTest do
  @moduledoc """
  What a workload says is read by name, and a map it does not have reads as an empty one: a run
  that has not ended has no record, and one made before something was kept does not have it.
  """

  use ExUnit.Case, async: true

  alias ControlPlane.{Workload, WorkloadView}

  defp workload(request, record \\ nil, provenance \\ nil),
    do: %Workload{workload: request, record: record, provenance: provenance}

  test "a workload with no record or request says nothing, and does not fail to" do
    bare = workload(nil)

    assert WorkloadView.request(bare) == %{}
    assert WorkloadView.record(bare) == %{}
    assert WorkloadView.provenance(bare) == %{}
    assert WorkloadView.pull_request_url(bare) == nil
    assert WorkloadView.pull_request_commit(bare) == nil
    assert WorkloadView.pull_request_branch(bare) == nil
    assert WorkloadView.gates(bare) == []
    assert WorkloadView.attempt(bare) == 0
    assert WorkloadView.restart(bare) == 0
    assert WorkloadView.lens(bare) == nil
    assert WorkloadView.approval(bare) == %{}
    assert WorkloadView.review_findings(bare) == []
    assert WorkloadView.athenaeum_ref(bare) == nil
    assert WorkloadView.pull_request(bare) == nil
    assert WorkloadView.completeness_trigger(bare) == nil
    assert WorkloadView.completeness_refused(bare) == nil
  end

  test "what the record kept of the pull request is read from the record" do
    w =
      workload(%{}, %{
        "pullRequest" => %{
          "url" => "https://github.com/a/b/pull/7",
          "commit" => "abc",
          "headBranch" => "heph/x"
        },
        "gates" => [%{"name" => "test"}],
        "ticketSha256" => "aa",
        "completeness" => %{"verdict" => "met"},
        "review" => %{"verdict" => "approved", "findings" => [%{"title" => "t"}]}
      })

    assert WorkloadView.pull_request(w)["commit"] == "abc"
    assert WorkloadView.pull_request_url(w) == "https://github.com/a/b/pull/7"
    assert WorkloadView.pull_request_commit(w) == "abc"
    assert WorkloadView.pull_request_branch(w) == "heph/x"
    assert WorkloadView.gates(w) == [%{"name" => "test"}]
    assert WorkloadView.ticket_sha256(w) == "aa"
    assert WorkloadView.completeness_verdict(w) == "met"
    assert WorkloadView.review_verdict(w) == "approved"
    assert WorkloadView.review_findings(w) == [%{"title" => "t"}]
  end

  test "what the request says is read from the request" do
    w =
      workload(
        %{
          "ticket" => %{"title" => "Make it", "url" => "https://github.com/a/b/issues/1"},
          "review" => %{"lens" => "rust"},
          "runtime" => %{"model" => "opus"},
          "approval" => %{"approvedBy" => "octocat", "approvedAt" => "2026-11-18T07:00:00Z"},
          "repository" => %{"baseBranch" => "main"},
          "revision" => %{"attempt" => 2},
          "completeness" => %{"trigger" => %{"kind" => "reopened"}, "refused" => "no evidence"},
          "restart" => 3
        },
        nil,
        %{"athenaeumRef" => "v0.34.0"}
      )

    assert WorkloadView.ticket_title(w) == "Make it"
    assert WorkloadView.ticket_url(w) == "https://github.com/a/b/issues/1"
    assert WorkloadView.lens(w) == "rust"
    assert WorkloadView.model_asked(w) == "opus"
    assert WorkloadView.approved_by(w) == "octocat"
    assert WorkloadView.approved_at(w) == "2026-11-18T07:00:00Z"
    assert WorkloadView.approval(w)["approvedBy"] == "octocat"
    assert WorkloadView.base_branch(w) == "main"
    assert WorkloadView.attempt(w) == 2
    assert WorkloadView.completeness_trigger(w) == %{"kind" => "reopened"}
    assert WorkloadView.completeness_refused(w) == "no evidence"
    assert WorkloadView.restart(w) == 3
    assert WorkloadView.athenaeum_ref(w) == "v0.34.0"
  end
end
