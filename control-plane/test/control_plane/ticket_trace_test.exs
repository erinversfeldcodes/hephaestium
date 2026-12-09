defmodule ControlPlane.TicketTraceTest do
  @moduledoc """
  One trace holds a ticket's whole life as the control plane kept it: its approval, every run,
  what each run's steps and gates did, the pushes, the pull request and what was announced on it.
  A run's parent is what caused it: the approval for the first, the run it revises or reads for a
  revision or a review, the merge for a judging. It is built from stored data, with no exporter.
  What the control plane does not keep is named, and is not made up.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{
    PullRequest,
    Repo,
    SettleAnnouncement,
    TicketTrace,
    Trace,
    Workload,
    Workloads
  }

  @repo "erinversfeldcodes/gazebolang"
  @at ~U[2026-12-05 08:00:00.000000Z]

  defp at(seconds), do: DateTime.add(@at, seconds, :second)

  # A run of the ticket, with the fields of its request a kind asks for, and what became of it.
  defp run(kind, attrs) do
    id = Ecto.UUID.generate()

    request =
      workload(id)
      |> put_in(["repository", "owner"], "erinversfeldcodes")
      |> put_in(["repository", "name"], "gazebolang")
      |> put_in(["ticket", "number"], "12")
      |> Map.merge(Map.get(attrs, :request, %{}))

    {:ok, created} = Workloads.create(request, parent: attrs[:parent])
    started = at(attrs.start)

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: Map.get(attrs, :state, "completed"),
        inserted_at: started,
        started_at: started,
        finished_at: at(attrs.finish),
        record: Map.get(attrs, :record, %{"outcome" => "OUTCOME_COMPLETED"})
      ]
    )

    {kind, created.id}
  end

  defp ticket do
    {_, implementation} =
      run(:implementation, %{
        start: 0,
        finish: 100,
        record: %{
          "pullRequest" => %{
            "url" => "https://github.com/#{@repo}/pull/7",
            "number" => "7",
            "commit" => "abcdef0123456789"
          },
          "gates" => [%{"name" => "format", "result" => %{"outcome" => "passed"}}]
        }
      })

    {_, review} =
      run(:review, %{
        start: 110,
        finish: 150,
        parent: implementation,
        request: %{"review" => %{"lens" => "elixir", "pullRequestNumber" => "7"}},
        record: %{"review" => %{"verdict" => "needs_revision"}}
      })

    {_, revision} =
      run(:revision, %{
        start: 160,
        finish: 220,
        parent: implementation,
        request: %{
          "revision" => %{
            "pullRequestNumber" => "7",
            "attempt" => 1,
            "trigger" => %{"kind" => "review_blocked", "lens" => "elixir", "findings" => 2}
          }
        },
        record: %{"pullRequest" => %{"number" => "7", "commit" => "0123456789abcdef"}}
      })

    {_, judging} =
      run(:completeness, %{
        start: 300,
        finish: 340,
        request: %{
          "completeness" => %{"trigger" => %{"kind" => "merged", "pullRequest" => 7}}
        }
      })

    Repo.insert!(%PullRequest{
      repository: @repo,
      number: 7,
      url: "https://github.com/#{@repo}/pull/7",
      state: "merged",
      checks: "passing",
      head_sha: "0123456789abcdef",
      changed_at: at(280),
      refreshed_at: at(281)
    })

    Repo.insert_all(SettleAnnouncement, [
      %{
        repository: @repo,
        number: 7,
        head_sha: "0123456789abcdef",
        state: "merged",
        announced_at: at(285)
      }
    ])

    %{implementation: implementation, review: review, revision: revision, judging: judging}
  end

  defp flat(%{} = span), do: [span | Enum.flat_map(span.children, &flat/1)]

  defp run_span(spans, id),
    do: Enum.find(spans, &(&1.attributes["heph.workload.id"] == id and &1.kind == "run"))

  test "a ticket with no run has no trace to show, and says so" do
    assert TicketTrace.build(@repo, 99) == :none
  end

  test "the trace is one tree under the ticket, one trace id for every span" do
    ids = ticket()
    {:ok, trace} = TicketTrace.build(@repo, 12) |> ok()

    spans = flat(trace.root)
    assert trace.trace_id == Trace.trace_id(@repo, 12)
    assert trace.root.name == "ticket #{@repo}##{12}"
    assert trace.root.kind == "ticket"
    assert trace.root.parent_id == nil
    assert Enum.map(spans, & &1.id) == Enum.uniq(Enum.map(spans, & &1.id))

    # Every span but the root has a parent that is in the tree.
    known = MapSet.new(spans, & &1.id)

    for span <- spans, span.parent_id != nil do
      assert span.parent_id in known, "#{span.name} has a parent that is not in the trace"
    end

    assert run_span(spans, ids.implementation)
  end

  test "what caused each run is its parent, and the cause is said on the run" do
    ids = ticket()
    {:ok, trace} = ok(TicketTrace.build(@repo, 12))
    spans = flat(trace.root)

    implementation = run_span(spans, ids.implementation)
    review = run_span(spans, ids.review)
    revision = run_span(spans, ids.revision)
    judging = run_span(spans, ids.judging)

    approval = Enum.find(spans, &(&1.kind == "approval"))
    assert approval.name == "approved by erinversfeldcodes"
    assert implementation.parent_id == approval.id
    assert implementation.attributes["heph.cause.kind"] == "approved"

    assert review.parent_id == implementation.id
    assert review.attributes["heph.cause.kind"] == "change_ready"

    assert revision.parent_id == implementation.id
    assert revision.attributes["heph.cause.kind"] == "review_blocked"
    assert revision.attributes["heph.cause.lens"] == "elixir"
    assert revision.attributes["heph.cause.findings"] == 2

    # The judging was started by the merge of pull request 7, whose change the revision made.
    assert judging.parent_id == revision.id
    assert judging.attributes["heph.cause.kind"] == "merged"
    assert judging.attributes["heph.cause.pull_request"] == 7
  end

  test "pushes, the pull request and what was announced on it are in the trace where they are kept" do
    ids = ticket()
    {:ok, trace} = ok(TicketTrace.build(@repo, 12))
    spans = flat(trace.root)

    push =
      Enum.find(spans, &(&1.kind == "push" and &1.parent_id == run_span(spans, ids.revision).id))

    assert push.name == "push 0123456"
    assert push.start == at(220)

    pull = Enum.find(spans, &(&1.kind == "pull_request"))
    assert pull.name == "pull request #7"
    assert pull.attributes["heph.pull_request.state"] == "merged"
    assert pull.attributes["heph.pull_request.checks"] == "passing"

    settle = Enum.find(spans, &(&1.kind == "settle"))
    assert settle.name == "settle announced merged"
    assert settle.parent_id == pull.id
  end

  test "what is not in the trace because the control plane keeps no record of it is named" do
    ticket()
    {:ok, trace} = ok(TicketTrace.build(@repo, 12))

    text = Enum.join(trace.not_recorded, " ")
    assert text =~ "webhook"
    assert text =~ "settle pass"
    assert text =~ "check run"
  end

  test "a run's span and its steps are the same ones that are exported, by id" do
    ids = ticket()
    {:ok, trace} = ok(TicketTrace.build(@repo, 12))
    span = run_span(flat(trace.root), ids.revision)

    assert span.id == Trace.span_id("workload", ids.revision)
  end

  defp ok(:none), do: :none
  defp ok(trace), do: {:ok, trace}
end
