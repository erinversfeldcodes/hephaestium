defmodule ControlPlane.Trace do
  @moduledoc """
  A workload is a span, and its steps and gates are its children. Spans are made from what the
  control plane keeps of a run (its row, the steps of its record and its events), at the moment
  its record is kept, and are sent to the endpoint a setting names. With no endpoint nothing is
  made and nothing is read for the purpose.

  The ids come from what the span is, not from a clock or a counter: a trace's id from the ticket
  (repository and number), a span's from its kind and key (a workload's id, a step's place in its
  run). Keeping a record twice makes the same spans, so a collector that takes a span by its id
  holds each once however often it is sent.

  What the events do not say is not guessed. A step with no start and end in the events (a run
  kept before they were written) is given the whole run's time and says so in
  `heph.step.time_known`. A cost is the unit and the amount as the record kept them, as parallel
  lists, one entry for each unit and source, never summed across units.
  """

  require Logger

  alias ControlPlane.{Workload, WorkloadKind, WorkloadState, Workloads}

  @type span :: %{
          trace_id: String.t(),
          span_id: String.t(),
          parent_span_id: String.t() | nil,
          name: String.t(),
          start_time: DateTime.t(),
          end_time: DateTime.t(),
          attributes: %{optional(String.t()) => term()},
          status: :ok | :unset | {:error, String.t()}
        }

  @doc "The 32 hex digits that name the trace of a ticket."
  @spec trace_id(String.t(), integer()) :: String.t()
  def trace_id(repository, number), do: digest("trace/#{repository}/#{number}", 16)

  @doc "The 16 hex digits that name one span, from what kind of span it is and what it is of."
  @spec span_id(String.t(), String.t()) :: String.t()
  def span_id(kind, key), do: digest("span/#{kind}/#{key}", 8)

  defp digest(text, bytes) do
    :crypto.hash(:sha256, text) |> binary_part(0, bytes) |> Base.encode16(case: :lower)
  end

  @doc "The endpoint spans are sent to, or nil where none is set and nothing is made."
  @spec endpoint() :: String.t() | nil
  def endpoint do
    case config()[:endpoint] do
      endpoint when is_binary(endpoint) and endpoint != "" -> endpoint
      _ -> nil
    end
  end

  defp exporter, do: config()[:exporter] || ControlPlane.Trace.Otlp
  defp config, do: Application.get_env(:control_plane, :otel) || []

  @doc """
  Send the spans of a workload whose record has been kept. Does nothing without an endpoint.
  It never fails what called it: spans are for a person reading, not for the run to depend on.
  What it can fail on is told by kind. A database that cannot be read for the events, and an
  exporter that fails or raises, are warnings, since they are the world's and a later record
  makes the same spans again. A fault in making the spans is an error that names where it was:
  that is a bug in this code, and a warning in a log nobody reads would keep it for ever.
  """
  @spec export(Ecto.UUID.t()) :: :ok
  def export(workload_id) do
    with endpoint when is_binary(endpoint) <- endpoint(),
         %Workload{} = workload <- Workloads.get(workload_id),
         {:ok, spans} <- make(workload) do
      send_spans(workload_id, spans, endpoint)
    end

    :ok
  end

  defp make(%Workload{id: id} = workload) do
    {:ok, ControlPlane.TicketTrace.export_spans(workload)}
  rescue
    error in [DBConnection.ConnectionError, Postgrex.Error] ->
      Logger.warning(
        "could not read what the spans of #{id} are made of: #{Exception.message(error)}"
      )

      :error

    error ->
      Logger.error(
        "a fault in making the spans of #{id}: " <>
          Exception.format(:error, error, __STACKTRACE__)
      )

      :error
  end

  defp send_spans(workload_id, spans, endpoint) do
    case exporter().export(spans, endpoint) do
      :ok ->
        :ok

      {:error, reason} ->
        Logger.warning("could not export the spans of #{workload_id}: #{reason}")
    end
  rescue
    # The exporter is code that talks to something else, and what it raises is not ours.
    error ->
      Logger.warning(
        "the exporter failed on the spans of #{workload_id}: #{Exception.message(error)}"
      )
  end

  @doc """
  The spans of one workload: itself, a child for each step of its record and each gate its events
  show. Pure: the same row and events make the same spans.
  """
  @spec workload_spans(%Workload{}, [%ControlPlane.Event{}], keyword()) :: [span()]
  def workload_spans(%Workload{} = workload, events, options \\ []) do
    record = workload.record || %{}
    trace = trace_id(workload.repository, workload.ticket_number)
    id = span_id("workload", workload.id)
    started = time(record["startedAt"]) || workload.started_at || first_time(events)
    finished = time(record["finishedAt"]) || workload.finished_at || last_time(events) || started

    root = %{
      trace_id: trace,
      span_id: id,
      parent_span_id: options[:parent],
      name: WorkloadKind.of(workload.workload),
      start_time: started,
      end_time: finished,
      attributes:
        %{
          "heph.span.kind" => "run",
          "heph.workload.id" => workload.id,
          "heph.workload.kind" => WorkloadKind.of(workload.workload),
          "heph.workload.state" => workload.state,
          "heph.repository" => workload.repository,
          "heph.ticket.number" => workload.ticket_number
        }
        |> put_costs(record["costs"])
        |> put_present("heph.models", record["modelsAnswered"])
        |> put_present("heph.outcome", record["outcome"])
        |> put_present(
          "heph.verdict",
          get_in(record, ["review", "verdict"]) || get_in(record, ["completeness", "verdict"])
        )
        |> put_present("heph.review.lens", get_in(workload.workload || %{}, ["review", "lens"]))
        |> put_present("heph.workload.reason", workload.reason)
        |> Map.merge(options[:attributes] || %{}),
      status: status(workload)
    }

    [
      root
      | steps(workload, record, events, trace, id, started, finished) ++
          gates(workload, events, trace, id)
    ]
  end

  defp status(%Workload{state: state, reason: reason}) do
    cond do
      state in WorkloadState.failed() -> {:error, reason || state}
      state in ~w(completed settled) -> :ok
      true -> :unset
    end
  end

  defp steps(workload, record, events, trace, parent, started, finished) do
    recorded = List.wrap(record["steps"])
    from_events = step_windows(events)

    recorded =
      case {recorded, record["costs"]} do
        {[], costs} when costs not in [nil, []] ->
          [
            %{
              "kind" => "KIND_" <> String.upcase(WorkloadKind.of(workload.workload)),
              "costs" => costs
            }
          ]

        _ ->
          recorded
      end

    recorded
    |> Enum.with_index()
    |> Enum.map(fn {step, index} ->
      window = Enum.at(from_events, index)
      kind = kind_name(step["kind"])
      lens = non_empty(step["lens"]) || (window && window.lens)

      %{
        trace_id: trace,
        span_id: span_id("step", "#{workload.id}/#{index}"),
        parent_span_id: parent,
        name: String.trim("step #{kind} #{lens}"),
        start_time: (window && window.start) || started,
        end_time: (window && window.end) || finished,
        attributes:
          %{
            "heph.span.kind" => "step",
            "heph.workload.id" => workload.id,
            "heph.step.index" => index,
            "heph.step.kind" => kind,
            "heph.step.round" => step["round"] || 0,
            "heph.step.time_known" => window != nil and window.end != nil
          }
          |> put_present("heph.step.lens", lens)
          |> put_present(
            "heph.step.verdict",
            non_empty(step["verdict"]) || (window && window.verdict)
          )
          |> put_present("heph.models", step["models"])
          |> put_costs(step["costs"]),
        status: :unset
      }
    end)
  end

  # The start and end of each step the run's events show, in the order they started. A step that
  # is tried again starts and ends once for each try.
  defp step_windows(events) do
    events
    |> Enum.reduce([], fn event, windows ->
      case event.event do
        %{"stepStarted" => started} ->
          windows ++
            [
              %{
                kind: started["kind"],
                round: started["round"] || 0,
                lens: non_empty(started["lens"]),
                start: event.time,
                end: nil,
                verdict: nil
              }
            ]

        %{"stepFinished" => finished} ->
          close(windows, finished, event.time)

        _ ->
          windows
      end
    end)
  end

  defp close(windows, finished, time) do
    case Enum.find_index(
           windows,
           &(&1.end == nil and &1.kind == finished["kind"] and
               &1.round == (finished["round"] || 0) and
               &1.lens == non_empty(finished["lens"]))
         ) do
      nil ->
        windows

      index ->
        List.update_at(
          windows,
          index,
          &%{&1 | end: time, verdict: non_empty(finished["verdict"])}
        )
    end
  end

  defp gates(workload, events, trace, parent) do
    events
    |> Enum.reduce({[], []}, fn event, {open, done} ->
      case event.event do
        %{"gateStarted" => %{"name" => name}} ->
          {open ++ [{name, event.time}], done}

        %{"gateFinished" => %{"name" => name} = finished} ->
          case List.keytake(open, name, 0) do
            {{_, started}, rest} -> {rest, done ++ [{name, started, event.time, finished}]}
            nil -> {open, done}
          end

        _ ->
          {open, done}
      end
    end)
    |> elem(1)
    |> Enum.with_index()
    |> Enum.map(fn {{name, started, ended, finished}, index} ->
      %{
        trace_id: trace,
        span_id: span_id("gate", "#{workload.id}/#{index}"),
        parent_span_id: parent,
        name: "gate #{name}",
        start_time: started,
        end_time: ended,
        attributes:
          %{
            "heph.span.kind" => "gate",
            "heph.workload.id" => workload.id,
            "heph.gate.name" => name
          }
          |> put_present("heph.gate.outcome", get_in(finished, ["result", "outcome"])),
        status: :unset
      }
    end)
  end

  defp put_costs(attributes, costs) when is_list(costs) and costs != [] do
    costs = Enum.filter(costs, &(is_binary(&1["unit"]) and is_number(&1["amount"])))

    attributes
    |> Map.put("heph.cost.unit", Enum.map(costs, &name(&1["unit"], "COST_UNIT_")))
    |> Map.put("heph.cost.amount", Enum.map(costs, &(&1["amount"] * 1.0)))
    |> Map.put("heph.cost.source", Enum.map(costs, &source(&1["source"])))
  end

  defp put_costs(attributes, _), do: attributes

  defp source(source) do
    case name(source || "", "SOURCE_") do
      "reported_by_runtime" -> "reported"
      "estimated_by_hephaestium" -> "estimated"
      other -> other
    end
  end

  defp name(text, prefix) when is_binary(text),
    do: text |> String.replace_prefix(prefix, "") |> String.downcase()

  defp kind_name("KIND_" <> kind), do: String.downcase(kind)
  defp kind_name(_), do: "implementation"

  defp put_present(attributes, _key, nil), do: attributes
  defp put_present(attributes, _key, ""), do: attributes
  defp put_present(attributes, _key, []), do: attributes
  defp put_present(attributes, key, value), do: Map.put(attributes, key, value)

  defp non_empty(""), do: nil
  defp non_empty(value), do: value

  defp time(text) when is_binary(text) do
    case DateTime.from_iso8601(text) do
      {:ok, time, _} -> time
      _ -> nil
    end
  end

  defp time(_), do: nil

  defp first_time([%{time: time} | _]), do: time
  defp first_time(_), do: DateTime.utc_now()

  defp last_time([]), do: nil
  defp last_time(events), do: List.last(events).time
end
