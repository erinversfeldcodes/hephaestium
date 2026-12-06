defmodule ControlPlane.TraceEventsTest do
  @moduledoc """
  What no other record keeps of a ticket (a webhook that named it, a settle pass that found
  something, a change in how its checks stood) is kept as an event, once for each thing it said,
  and is in the ticket's trace.
  """

  use ControlPlane.DataCase, async: false

  import Ecto.Query
  import ControlPlane.Fixtures

  alias ControlPlane.{Change, Fixtures, PullRequests, Repo, StandInCodeHost, StandInSystems}
  alias ControlPlane.{TicketTrace, TraceEvents, Workload, Workloads}
  alias ControlPlane.Webhooks.{Event, Handle}

  @repo "erinversfeldcodes/gazebolang"

  defp kinds(subject, number) do
    Repo.all(
      from e in TraceEvents,
        where: e.repository == ^@repo and e.subject == ^subject and e.number == ^number,
        order_by: [e.at, e.id],
        select: {e.kind, e.detail}
    )
  end

  setup do
    start_supervised!(StandInSystems)

    saved =
      for key <- [:systems, :intake], do: {key, Application.fetch_env(:control_plane, key)}

    Application.put_env(:control_plane, :systems, %{
      @repo => %{
        tracker: {ControlPlane.StandInTracker, @repo},
        code_host: {StandInCodeHost, @repo}
      }
    })

    Application.put_env(:control_plane, :intake, repositories: [@repo])

    on_exit(fn ->
      for {key, saved} <- saved do
        case saved do
          {:ok, value} -> Application.put_env(:control_plane, key, value)
          :error -> Application.delete_env(:control_plane, key)
        end
      end
    end)

    :ok
  end

  describe "noting" do
    test "keeps an event, and does not keep the same one again until something else was said" do
      TraceEvents.note(@repo, :pull_request, 7, "checks", %{"state" => "pending"})
      TraceEvents.note(@repo, :pull_request, 7, "checks", %{"state" => "pending"})
      TraceEvents.note(@repo, :pull_request, 7, "checks", %{"state" => "failing"})
      TraceEvents.note(@repo, :pull_request, 7, "checks", %{"state" => "pending"})

      assert [
               {"checks", %{"state" => "pending"}},
               {"checks", %{"state" => "failing"}},
               {"checks", %{"state" => "pending"}}
             ] =
               kinds("pull_request", 7)
    end

    test "keeps nothing for an event that names no ticket or pull request" do
      assert TraceEvents.note(@repo, :ticket, nil, "webhook", %{"event" => "base_moved"}) == :ok
      assert Repo.aggregate(TraceEvents, :count) == 0
    end

    test "is not a ticket's and a pull request's of the same number" do
      TraceEvents.note(@repo, :ticket, 7, "webhook", %{"event" => "ticket_closed"})
      TraceEvents.note(@repo, :pull_request, 7, "webhook", %{"event" => "change_merged"})

      assert [{"webhook", %{"event" => "ticket_closed"}}] = kinds("ticket", 7)
      assert [{"webhook", %{"event" => "change_merged"}}] = kinds("pull_request", 7)
    end

    test "is pruned once older than the time given" do
      TraceEvents.note(@repo, :ticket, 7, "webhook", %{})
      assert TraceEvents.prune(DateTime.add(DateTime.utc_now(), -60, :second)) == 0
      assert TraceEvents.prune(DateTime.add(DateTime.utc_now(), 60, :second)) == 1
    end
  end

  describe "where it is noted" do
    defp an_event(kind, number, extra \\ []) do
      struct!(
        %Event{
          kind: kind,
          source: "github",
          repository: @repo,
          number: number,
          at: DateTime.utc_now(),
          delivery_id: Ecto.UUID.generate()
        },
        extra
      )
    end

    test "a webhook that names a ticket is an event of the ticket, and one that names a change, of the pull request" do
      Handle.run(an_event(:ticket_closed, 12))
      Handle.run(an_event(:change_updated, 52))
      Handle.run(an_event(:comment_added, 52, on: :change))

      assert [{"webhook", %{"event" => "ticket_closed"}}] = kinds("ticket", 12)

      assert [
               {"webhook", %{"event" => "change_updated"}},
               {"webhook", %{"event" => "comment_added"}}
             ] =
               kinds("pull_request", 52)
    end

    test "a webhook of a repository that is not watched is nothing" do
      Handle.run(%{an_event(:ticket_closed, 12) | repository: "someone/else"})

      assert Repo.aggregate(TraceEvents, :count) == 0
    end

    test "a change in how a pull request's checks stand is an event, and a read that finds the same is not" do
      id = Ecto.UUID.generate()
      {:ok, _} = Workloads.create(put_in(Fixtures.workload(id), ["ticket", "number"], "12"))
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: "completed"])

      Workloads.keep_record(id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "pullRequest" => %{"url" => "https://github.com/#{@repo}/pull/52"}
      })

      change = %Change{
        number: 52,
        url: "https://github.com/#{@repo}/pull/52",
        state: :open,
        head_sha: "abc"
      }

      run = fn state, conclusion ->
        %ControlPlane.Check{name: "ci", state: state, conclusion: conclusion}
      end

      for checks <- [[run.(:running, nil)], [run.(:running, nil)], [run.(:completed, "failure")]] do
        StandInSystems.answer(:code_host, :change, {:ok, change})
        StandInSystems.answer(:code_host, :checks, {:ok, checks})
        PullRequests.refresh(@repo, 52)
      end

      assert [
               {"checks", %{"state" => "open", "checks" => "pending"}},
               {"checks", %{"state" => "open", "checks" => "failing"}}
             ] = kinds("pull_request", 52)
    end
  end

  describe "a settle pass" do
    test "that could not look at the pull request is an event of the ticket, and a second that finds the same is not" do
      id = Ecto.UUID.generate()
      {:ok, _} = Workloads.create(put_in(Fixtures.workload(id), ["ticket", "number"], "12"))
      Repo.update_all(from(w in Workload, where: w.id == ^id), set: [state: "completed"])

      Workloads.keep_record(id, %{
        "outcome" => "OUTCOME_COMPLETED",
        "pullRequest" => %{"url" => "https://github.com/#{@repo}/pull/52"}
      })

      StandInSystems.answer(:code_host, :change, {:error, "the host is down"})

      for _ <- 1..2, do: ControlPlane.Settle.one(Workloads.get(id))

      assert [{"settle", %{"result" => "waiting: the host is down"}}] = kinds("ticket", 12)
    end
  end

  describe "in the ticket's trace" do
    test "each is a span under the ticket, at the time it was noted, and what is not kept is still named" do
      {:ok, created} = Workloads.create(put_in(workload(), ["ticket", "number"], "12"))
      Repo.update_all(from(w in Workload, where: w.id == ^created.id), set: [state: "completed"])
      TraceEvents.note(@repo, :ticket, 12, "webhook", %{"event" => "ticket_edited"})
      TraceEvents.note(@repo, :ticket, 12, "settle", %{"result" => "waiting: checks are pending"})

      assert {:ok, trace} = ok(TicketTrace.build(@repo, 12))
      spans = flat(trace.root)

      assert %{kind: "event", attributes: attributes} =
               Enum.find(spans, &(&1.name == "webhook ticket_edited"))

      assert attributes["heph.event.event"] == "ticket_edited"
      assert Enum.find(spans, &(&1.name == "settle waiting: checks are pending"))

      text = Enum.join(trace.not_recorded, " ")
      assert text =~ "before they were noted"
      refute text =~ "only an id and the time received"
    end
  end

  defp ok(:none), do: :none
  defp ok(trace), do: {:ok, trace}

  defp flat(node), do: [node | Enum.flat_map(node.children, &flat/1)]
end
