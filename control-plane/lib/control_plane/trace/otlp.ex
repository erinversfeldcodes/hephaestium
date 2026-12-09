defmodule ControlPlane.Trace.Otlp do
  @moduledoc """
  Sends spans to a collector as OTLP over HTTP with a JSON body, to `/v1/traces` of the endpoint
  that is set. This is written here and not taken from the OpenTelemetry packages: the spans are
  made after the fact from the run's record, with ids the control plane chooses, which the SDK's
  tracer cannot be given, so what is needed of the protocol is its encoding and one POST.

  The send is made in a process of its own so that keeping a record never waits on a collector,
  and a failure is logged and nothing else. Ids are hex, times are nanoseconds as strings, and a
  64-bit integer is a string, as OTLP's JSON mapping says.
  """

  @behaviour ControlPlane.Trace.Exporter

  require Logger

  @timeout 5_000

  @impl true
  def export(spans, endpoint) do
    Task.start(fn ->
      case send_spans(spans, endpoint) do
        :ok ->
          :ok

        {:error, reason} ->
          Logger.warning("could not send spans to #{where(endpoint)}: #{reason}")
      end
    end)

    :ok
  end

  @doc "Send the spans now and answer how it went. `export/2` is this, in a process of its own."
  @spec send_spans([map()], String.t()) :: :ok | {:error, String.t()}
  def send_spans(spans, endpoint) do
    url = String.trim_trailing(endpoint, "/") <> "/v1/traces"
    body = Jason.encode!(encode(spans))

    request = {String.to_charlist(url), [], ~c"application/json", body}

    case :httpc.request(:post, request, http_options(url), body_format: :binary) do
      {:ok, {{_, status, _}, _, _}} when status in 200..299 ->
        :ok

      {:ok, {{_, status, _}, _, _}} ->
        {:error, "the collector answered #{status}"}

      {:error, reason} ->
        {:error, "the collector could not be reached: #{inspect_reason(reason)}"}
    end
  end

  @doc "The OTLP JSON body for these spans."
  @spec encode([map()]) :: map()
  def encode(spans) do
    %{
      "resourceSpans" => [
        %{
          "resource" => %{
            "attributes" => [attribute("service.name", "hephaestium-control-plane")]
          },
          "scopeSpans" => [
            %{"scope" => %{"name" => "hephaestium"}, "spans" => Enum.map(spans, &span/1)}
          ]
        }
      ]
    }
  end

  defp span(span) do
    %{
      "traceId" => span.trace_id,
      "spanId" => span.span_id,
      "name" => span.name,
      "kind" => 1,
      "startTimeUnixNano" => nanoseconds(span.start_time),
      "endTimeUnixNano" => nanoseconds(span.end_time),
      "attributes" =>
        Enum.map(Enum.sort(span.attributes), fn {key, value} -> attribute(key, value) end),
      "status" => status(span.status)
    }
    |> put_parent(span.parent_span_id)
  end

  defp put_parent(map, nil), do: map
  defp put_parent(map, parent), do: Map.put(map, "parentSpanId", parent)

  defp status(:ok), do: %{"code" => 1}
  defp status(:unset), do: %{"code" => 0}
  defp status({:error, message}), do: %{"code" => 2, "message" => message}

  defp nanoseconds(time), do: time |> DateTime.to_unix(:nanosecond) |> Integer.to_string()

  defp attribute(key, value), do: %{"key" => key, "value" => value(value)}

  defp value(value) when is_binary(value), do: %{"stringValue" => value}
  defp value(value) when is_boolean(value), do: %{"boolValue" => value}
  defp value(value) when is_integer(value), do: %{"intValue" => Integer.to_string(value)}
  defp value(value) when is_float(value), do: %{"doubleValue" => value}

  defp value(values) when is_list(values),
    do: %{"arrayValue" => %{"values" => Enum.map(values, &value/1)}}

  defp value(other), do: %{"stringValue" => inspect(other)}

  defp http_options(url) do
    base = [timeout: @timeout, connect_timeout: @timeout]

    if String.starts_with?(url, "https") do
      [
        ssl: [
          verify: :verify_peer,
          cacerts: :public_key.cacerts_get(),
          customize_hostname_check: [
            match_fun: :public_key.pkix_verify_hostname_match_fun(:https)
          ]
        ]
      ] ++ base
    else
      base
    end
  end

  defp inspect_reason({:failed_connect, _}), do: "the connection failed"
  defp inspect_reason(:timeout), do: "it timed out"
  defp inspect_reason(_), do: "the request failed"

  # Only where the spans go, never what the address carries with it (a user name and password, a
  # token in a query): a log line is read by more people than the setting is.
  defp where(endpoint) do
    case URI.parse(endpoint) do
      %URI{host: host} when is_binary(host) and host != "" -> host
      _ -> "the configured endpoint"
    end
  end
end
