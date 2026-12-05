defmodule ControlPlane.TraceOtlpTest do
  @moduledoc """
  What goes over the wire to a collector: OTLP's JSON encoding of spans, posted to `/v1/traces`
  of the endpoint set. The collector here is a local socket that keeps the request, so this
  shows what is sent, not that a real collector accepts it.
  """

  use ControlPlane.DataCase, async: false

  import ControlPlane.Fixtures

  alias ControlPlane.Trace.Otlp
  alias ControlPlane.Workloads

  @span %{
    trace_id: String.duplicate("a", 32),
    span_id: String.duplicate("b", 16),
    parent_span_id: nil,
    name: "implementation",
    start_time: ~U[2026-12-05 08:00:00.000000Z],
    end_time: ~U[2026-12-05 08:02:40.500000Z],
    attributes: %{
      "heph.workload.id" => "w-1",
      "heph.step.index" => 2,
      "heph.step.time_known" => true,
      "heph.cost.unit" => ["usd"],
      "heph.cost.amount" => [0.5]
    },
    status: {:error, "a gate failed"}
  }

  # A collector that answers `status` to the first request and sends the test what it was.
  defp collector(status) do
    {:ok, listener} = :gen_tcp.listen(0, [:binary, active: false, reuseaddr: true])
    {:ok, port} = :inet.port(listener)
    test = self()

    spawn_link(fn ->
      {:ok, socket} = :gen_tcp.accept(listener, 5_000)
      request = read(socket, "")
      send(test, {:asked, request})

      :gen_tcp.send(
        socket,
        "HTTP/1.1 #{status} X\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}"
      )

      :gen_tcp.close(socket)
    end)

    "http://127.0.0.1:#{port}"
  end

  defp read(socket, so_far) do
    {:ok, data} = :gen_tcp.recv(socket, 0, 5_000)
    so_far = so_far <> data

    with [head, body] <- String.split(so_far, "\r\n\r\n", parts: 2),
         [_, length] <- Regex.run(~r/content-length: (\d+)/i, head),
         true <- byte_size(body) >= String.to_integer(length) do
      so_far
    else
      _ -> read(socket, so_far)
    end
  end

  test "spans are posted as OTLP JSON to /v1/traces of the endpoint" do
    endpoint = collector(200)

    assert Otlp.send_spans([@span], endpoint) == :ok

    assert_receive {:asked, request}
    assert request =~ "POST /v1/traces HTTP/1.1"
    assert request =~ ~r/content-type: application\/json/i

    [_, body] = String.split(request, "\r\n\r\n", parts: 2)

    assert %{"resourceSpans" => [%{"resource" => resource, "scopeSpans" => [scope]}]} =
             Jason.decode!(body)

    assert %{"key" => "service.name", "value" => %{"stringValue" => "hephaestium-control-plane"}} in resource[
             "attributes"
           ]

    [span] = scope["spans"]
    assert span["traceId"] == String.duplicate("a", 32)
    assert span["spanId"] == String.duplicate("b", 16)
    refute Map.has_key?(span, "parentSpanId")
    assert span["name"] == "implementation"
    assert span["startTimeUnixNano"] == "1796457600000000000"
    assert span["endTimeUnixNano"] == "1796457760500000000"
    assert span["status"] == %{"code" => 2, "message" => "a gate failed"}

    attributes = Map.new(span["attributes"], &{&1["key"], &1["value"]})
    assert attributes["heph.workload.id"] == %{"stringValue" => "w-1"}
    assert attributes["heph.step.index"] == %{"intValue" => "2"}
    assert attributes["heph.step.time_known"] == %{"boolValue" => true}

    assert attributes["heph.cost.unit"] == %{
             "arrayValue" => %{"values" => [%{"stringValue" => "usd"}]}
           }

    assert attributes["heph.cost.amount"] == %{
             "arrayValue" => %{"values" => [%{"doubleValue" => 0.5}]}
           }
  end

  test "a collector that refuses is an error that says so" do
    endpoint = collector(503)
    assert {:error, reason} = Otlp.send_spans([@span], endpoint)
    assert reason =~ "503"
  end

  test "a collector nobody answers for is an error, not a crash" do
    assert {:error, _} = Otlp.send_spans([@span], "http://127.0.0.1:1")
  end

  test "a span's parent is sent when it has one" do
    endpoint = collector(200)
    :ok = Otlp.send_spans([%{@span | parent_span_id: String.duplicate("c", 16)}], endpoint)
    assert_receive {:asked, request}
    assert request =~ ~s("parentSpanId":"#{String.duplicate("c", 16)}")
  end

  test "keeping a run's record sends its spans to the endpoint that is set, with the default exporter" do
    saved = Application.fetch_env(:control_plane, :otel)
    Application.put_env(:control_plane, :otel, endpoint: collector(200))

    on_exit(fn ->
      case saved do
        {:ok, value} -> Application.put_env(:control_plane, :otel, value)
        :error -> Application.delete_env(:control_plane, :otel)
      end
    end)

    {:ok, workload} = Workloads.create(workload())

    Workloads.keep_record(workload.id, %{
      "startedAt" => "2026-12-05T08:00:00Z",
      "finishedAt" => "2026-12-05T08:01:00Z",
      "costs" => [
        %{"unit" => "COST_UNIT_USD", "amount" => 0.25, "source" => "SOURCE_REPORTED_BY_RUNTIME"}
      ]
    })

    assert_receive {:asked, request}, 5_000
    assert request =~ "POST /v1/traces"
    assert request =~ workload.id
    assert request =~ "heph.cost.amount"
  end
end
