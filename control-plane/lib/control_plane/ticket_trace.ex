defmodule ControlPlane.TicketTrace do
  @moduledoc """
  A ticket's whole life as one trace, built from what the control plane kept and nothing else, so
  it works with no exporter: the approval that started it, every run with its steps and gates,
  the commits the runs pushed, the pull request as last seen and what was announced on it.

  A run's parent is what caused it. The first run's is the approval. A revision's is the run it
  revises, and a review's the run whose change it reads (the workload's `parent_id`). A judging
  that a merge started has the run that made the merged change; one the schedule or a person's
  new approval started hangs from the ticket. Each run says what started it in `heph.cause.*`,
  from the trigger the control plane recorded when it made the run. A run made before the trigger
  was recorded says `unknown` and is not guessed.

  What the control plane keeps no record of is not in the trace, and `not_recorded` says so, so
  that a missing span is never read as something that did not happen.
  """

  import Ecto.Query

  alias ControlPlane.{
    Events,
    PullRequest,
    Repo,
    SettleAnnouncement,
    Trace,
    TraceEvents,
    Workload,
    WorkloadKind
  }

  alias ControlPlane.Workloads

  @not_recorded [
    "webhook deliveries, settle passes and changes in how the checks stood before they were noted: nothing earlier than the trace's events is kept of them",
    "a webhook delivery or a settle pass that said what the last one said: it is kept once, when it first said it",
    "check runs: only a change in how the pull request's checks stand as a whole is kept, not each run or when it ended"
  ]

  @doc """
  The trace of a ticket: its id, the tree of spans under the ticket's own, and what is not in it.
  `:none` for a ticket with no run.
  """
  @spec build(String.t(), integer()) :: map() | :none
  def build(repository, number) do
    case Workloads.for_ticket(repository, number) do
      [] ->
        :none

      workloads ->
        events = Events.shape(Enum.map(workloads, & &1.id))
        spans = spans(repository, number, workloads, events)

        %{
          trace_id: Trace.trace_id(repository, number),
          root: tree(spans, root_id(repository, number)),
          not_recorded: @not_recorded
        }
    end
  end

  @doc """
  The spans of one run as they are exported: the run, its steps and its gates, hung from the run
  that caused it where it was one. A parent that is not a run (the approval, the ticket) is not
  exported, so a collector shows such a run as a root of the ticket's trace.
  """
  @spec export_spans(%Workload{}) :: [Trace.span()]
  def export_spans(%Workload{} = workload) do
    siblings = Workloads.for_ticket(workload.repository, workload.ticket_number)
    cause = cause(workload, siblings)
    events = Events.shape([workload.id])[workload.id] || []

    parent =
      case cause.parent do
        {:run, id} -> Trace.span_id("workload", id)
        _ -> nil
      end

    Trace.workload_spans(workload, events, parent: parent, attributes: cause_attributes(cause))
  end

  @doc """
  What started a run, and the run that caused it where one did: `%{kind, detail, parent}`, the
  parent being `{:run, id}`, `:approval` or `:root`.
  """
  @spec cause(%Workload{}, [%Workload{}]) :: map()
  def cause(%Workload{workload: request} = workload, siblings) do
    request = request || %{}
    known = MapSet.new(siblings, & &1.id)

    case WorkloadKind.of(request) do
      "revision" ->
        trigger = get_in(request, ["revision", "trigger"]) || %{"kind" => "unknown"}
        from_trigger(trigger, parent_run(workload, known))

      "review" ->
        parent =
          parent_run(workload, known) ||
            maker_of(siblings, workload, pull_number(request["review"]))

        %{kind: "change_ready", detail: %{}, parent: parent || :root}

      "completeness" ->
        trigger = get_in(request, ["completeness", "trigger"]) || %{"kind" => "unknown"}
        number = trigger["pullRequest"] && to_int(trigger["pullRequest"])

        parent =
          if trigger["kind"] == "merged" and number,
            do: maker_of(siblings, workload, number)

        from_trigger(trigger, parent || :root)

      "gap" ->
        %{kind: "questioning", detail: %{}, parent: parent_run(workload, known) || :root}

      _ ->
        approval = request["approval"] || %{}

        %{
          kind: "approved",
          detail:
            put_present(%{}, "approved_by", approval["approvedBy"])
            |> put_present("approved_at", approval["approvedAt"]),
          parent: :approval
        }
    end
  end

  defp from_trigger(trigger, parent) do
    detail =
      %{}
      |> put_present("gate", trigger["gate"])
      |> put_present("lens", trigger["lens"])
      |> put_present("findings", trigger["findings"])
      |> put_present("checks", trigger["checks"])
      |> put_present("pull_request", trigger["pullRequest"] && to_int(trigger["pullRequest"]))

    %{kind: trigger["kind"] || "unknown", detail: detail, parent: parent || :root}
  end

  defp parent_run(%Workload{parent_id: nil}, _known), do: nil

  defp parent_run(%Workload{parent_id: parent}, known),
    do: if(parent in known, do: {:run, parent})

  # The run that made the change a pull request was at: the latest to have pushed to it before
  # this run was made.
  defp maker_of(_siblings, _workload, nil), do: nil

  defp maker_of(siblings, workload, number) do
    siblings
    |> Enum.filter(fn s ->
      s.id != workload.id and pull_number(s.record && s.record["pullRequest"]) == number and
        DateTime.compare(s.inserted_at, workload.inserted_at) == :lt
    end)
    |> Enum.max_by(&DateTime.to_unix(&1.finished_at || &1.inserted_at, :microsecond), fn ->
      nil
    end)
    |> case do
      nil -> nil
      maker -> {:run, maker.id}
    end
  end

  defp cause_attributes(%{kind: kind, detail: detail} = cause) do
    attributes =
      Map.new(detail, fn {key, value} -> {"heph.cause.#{key}", value} end)
      |> Map.put("heph.cause.kind", kind)

    case cause.parent do
      {:run, id} -> Map.put(attributes, "heph.cause.parent", Trace.span_id("workload", id))
      _ -> attributes
    end
  end

  # Every span of the ticket, flat, each with its parent's id.
  defp spans(repository, number, workloads, events) do
    root = root_id(repository, number)

    runs =
      Enum.flat_map(workloads, fn workload ->
        cause = cause(workload, workloads)
        parent = parent_id(cause, workload, root, repository, number)

        Trace.workload_spans(workload, events[workload.id] || [],
          parent: parent,
          attributes: cause_attributes(cause)
        )
        |> Enum.map(&as_node/1)
      end)

    approvals = approvals(workloads, repository, number, root)
    pushes = pushes(workloads)
    pulls = pull_requests(workloads, repository, root)

    events = events(workloads, repository, number, root)

    all = runs ++ approvals ++ pushes ++ pulls.spans ++ events
    [ticket_span(repository, number, all) | all]
  end

  defp parent_id(%{parent: {:run, id}}, _w, _root, _r, _n), do: Trace.span_id("workload", id)
  defp parent_id(%{parent: :root}, _w, root, _r, _n), do: root

  defp parent_id(%{parent: :approval}, workload, _root, repository, number),
    do: approval_id(repository, number, workload)

  defp root_id(repository, number), do: Trace.span_id("ticket", "#{repository}##{number}")

  defp approval_id(repository, number, %Workload{workload: request}) do
    at = get_in(request || %{}, ["approval", "approvedAt"]) || "unknown"
    Trace.span_id("approval", "#{repository}##{number}/#{at}")
  end

  # One span for each approval, at the time the approval says. It is what the first run, and each
  # run started again, hangs from.
  defp approvals(workloads, repository, number, root) do
    workloads
    |> Enum.filter(&(WorkloadKind.of(&1.workload) == "implementation"))
    |> Enum.uniq_by(&approval_id(repository, number, &1))
    |> Enum.map(fn workload ->
      approval = get_in(workload.workload, ["approval"]) || %{}
      at = time(approval["approvedAt"]) || workload.inserted_at

      %{
        id: approval_id(repository, number, workload),
        parent_id: root,
        name: "approved by #{approval["approvedBy"] || "an unknown login"}",
        kind: "approval",
        start: at,
        end: at,
        status: "unset",
        status_message: nil,
        attributes:
          put_present(
            %{"heph.span.kind" => "approval"},
            "heph.approved_by",
            approval["approvedBy"]
          )
      }
    end)
  end

  # What was noted of the ticket and of the pull requests it opened: a webhook, a settle pass and a
  # change in how the checks stood, each at the time it was noted, under the ticket.
  defp events(workloads, repository, number, root) do
    pull_requests =
      workloads
      |> Enum.map(&pull_number(&1.record && &1.record["pullRequest"]))
      |> Enum.reject(&is_nil/1)
      |> Enum.uniq()

    for event <- TraceEvents.of_ticket(repository, number, pull_requests) do
      detail = event.detail |> Map.values() |> Enum.map(&to_string/1)

      %{
        id: Trace.span_id("event", event.id),
        parent_id: root,
        name: String.trim("#{event.kind} #{Enum.join(detail, " ")}"),
        kind: "event",
        start: event.at,
        end: event.at,
        status: "unset",
        status_message: nil,
        attributes:
          Map.new(event.detail, fn {key, value} -> {"heph.event.#{key}", value} end)
          |> Map.merge(%{
            "heph.span.kind" => "event",
            "heph.event.kind" => event.kind,
            "heph.event.subject" => event.subject,
            "heph.event.number" => event.number
          })
      }
    end
  end

  defp pushes(workloads) do
    for workload <- workloads,
        commit = get_in(workload.record || %{}, ["pullRequest", "commit"]),
        is_binary(commit) and commit != "" do
      at = workload.finished_at || workload.inserted_at

      %{
        id: Trace.span_id("push", workload.id),
        parent_id: Trace.span_id("workload", workload.id),
        name: "push #{String.slice(commit, 0, 7)}",
        kind: "push",
        start: at,
        end: at,
        status: "unset",
        status_message: nil,
        attributes: %{"heph.span.kind" => "push", "heph.commit" => commit}
      }
    end
  end

  # The pull request as last seen, hung from the run that opened it, and what was announced on it.
  defp pull_requests(workloads, repository, root) do
    numbers =
      workloads
      |> Enum.map(&pull_number(&1.record && &1.record["pullRequest"]))
      |> Enum.reject(&is_nil/1)
      |> Enum.uniq()

    if numbers == [] do
      %{spans: []}
    else
      rows =
        Repo.all(
          from p in PullRequest, where: p.repository == ^repository and p.number in ^numbers
        )

      announcements =
        Repo.all(
          from a in SettleAnnouncement,
            where: a.repository == ^repository and a.number in ^numbers,
            order_by: [a.announced_at, a.head_sha, a.state]
        )

      pulls =
        for row <- rows do
          opener =
            Enum.find(workloads, fn w ->
              pull_number(w.record && w.record["pullRequest"]) == row.number
            end)

          %{
            id: Trace.span_id("pull_request", "#{repository}##{row.number}"),
            parent_id: if(opener, do: Trace.span_id("workload", opener.id), else: root),
            name: "pull request ##{row.number}",
            kind: "pull_request",
            start: row.changed_at,
            end: row.changed_at,
            status: "unset",
            status_message: nil,
            attributes: %{
              "heph.span.kind" => "pull_request",
              "heph.pull_request.number" => row.number,
              "heph.pull_request.state" => row.state,
              "heph.pull_request.checks" => row.checks,
              "heph.pull_request.head_sha" => row.head_sha
            }
          }
        end

      settles =
        for a <- announcements do
          %{
            id: Trace.span_id("settle", "#{repository}##{a.number}/#{a.head_sha}/#{a.state}"),
            parent_id: Trace.span_id("pull_request", "#{repository}##{a.number}"),
            name: "settle announced #{a.state}",
            kind: "settle",
            start: a.announced_at,
            end: a.announced_at,
            status: "unset",
            status_message: nil,
            attributes: %{
              "heph.span.kind" => "settle",
              "heph.pull_request.number" => a.number,
              "heph.pull_request.head_sha" => a.head_sha,
              "heph.settle.state" => a.state
            }
          }
        end

      # A settle announcement whose pull request row is missing hangs from the ticket.
      known = MapSet.new(pulls, & &1.id)

      settles =
        Enum.map(settles, fn s ->
          if s.parent_id in known, do: s, else: %{s | parent_id: root}
        end)

      %{spans: pulls ++ settles}
    end
  end

  defp ticket_span(repository, number, spans) do
    starts = Enum.map(spans, & &1.start)
    ends = Enum.map(spans, & &1.end)

    %{
      id: root_id(repository, number),
      parent_id: nil,
      name: "ticket #{repository}##{number}",
      kind: "ticket",
      start: Enum.min(starts, DateTime),
      end: Enum.max(ends, DateTime),
      status: "unset",
      status_message: nil,
      attributes: %{
        "heph.span.kind" => "ticket",
        "heph.repository" => repository,
        "heph.ticket.number" => number
      }
    }
  end

  # A span of `Trace` as a node of the tree.
  defp as_node(span) do
    {status, message} =
      case span.status do
        {:error, message} -> {"error", message}
        :ok -> {"ok", nil}
        :unset -> {"unset", nil}
      end

    %{
      id: span.span_id,
      parent_id: span.parent_span_id,
      name: span.name,
      kind: span.attributes["heph.span.kind"],
      start: span.start_time,
      end: span.end_time,
      status: status,
      status_message: message,
      attributes: span.attributes
    }
  end

  defp tree(spans, root_id) do
    by_parent = Enum.group_by(spans, & &1.parent_id)
    root = Enum.find(spans, &(&1.id == root_id))
    grow(root, by_parent)
  end

  defp grow(span, by_parent) do
    children =
      by_parent
      |> Map.get(span.id, [])
      |> Enum.sort_by(&{DateTime.to_unix(&1.start, :microsecond), &1.id})
      |> Enum.map(&grow(&1, by_parent))

    Map.put(span, :children, children)
  end

  defp pull_number(nil), do: nil

  defp pull_number(%{} = map) do
    cond do
      value = map["number"] || map["pullRequestNumber"] -> to_int(value)
      url = map["url"] -> url_number(url)
      true -> nil
    end
  end

  defp url_number(url) do
    case Regex.run(~r{/pull/(\d+)$}, url) do
      [_, number] -> String.to_integer(number)
      _ -> nil
    end
  end

  defp to_int(value) when is_integer(value), do: value

  defp to_int(value) when is_binary(value) do
    case Integer.parse(value) do
      {number, ""} -> number
      _ -> nil
    end
  end

  defp to_int(_), do: nil

  defp time(text) when is_binary(text) do
    case DateTime.from_iso8601(text) do
      {:ok, time, _} -> time
      _ -> nil
    end
  end

  defp time(_), do: nil

  defp put_present(map, _key, nil), do: map
  defp put_present(map, _key, ""), do: map
  defp put_present(map, _key, []), do: map
  defp put_present(map, key, value), do: Map.put(map, key, value)
end
