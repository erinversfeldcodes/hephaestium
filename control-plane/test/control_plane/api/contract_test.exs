defmodule ControlPlane.Api.ContractTest do
  @moduledoc """
  What the control plane really sends to the dashboard, kept as files the dashboard's own tests parse.

  The dashboard's tests write the answers they expect from their own fixtures, so they agree with
  themselves and say nothing of what the control plane does. This test seeds a ticket and its
  runs, asks the real router for each answer the dashboard reads, and compares it with the file
  kept in `dashboard/src/contract/`. A change of what the control plane sends fails here until the
  files are written again with `UPDATE_CONTRACT=1 mix test test/control_plane/api/contract_test.exs`,
  and the dashboard's test then shows whether its parsers still read them.

  What changes from run to run (the ids the database makes and the times of the day) is put in a
  fixed form before the comparison, so that the files are the same on every machine. The names and
  the shape of every field are exactly as sent.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Test
  import Plug.Conn
  import Ecto.Query, only: [from: 2]

  alias ControlPlane.Api.{Router, Session, Settings, UsedStates}
  alias ControlPlane.{Events, Fixtures, StandInGitHubLogin, Workload, Workloads}

  @repository "erinversfeldcodes/gazebolang"
  @directory Path.expand("../../../../dashboard/src/contract", __DIR__)
  @secret String.duplicate("k", 64)

  # The run the answers are about, and the one it was compared with: ids that never change.
  @implementation "00000000-0000-4000-8000-000000000001"
  @review "00000000-0000-4000-8000-000000000002"
  @asked "00000000-0000-4000-8000-000000000003"
  @queued "00000000-0000-4000-8000-000000000004"
  @merged_verdict "00000000-0000-4000-8000-000000000005"
  @scheduled_verdict "00000000-0000-4000-8000-000000000006"
  @fixed_ids [@implementation, @review, @asked, @queued, @merged_verdict, @scheduled_verdict]

  @base ~U[2026-11-18 07:00:00Z]

  # Each file, the path the dashboard asks for it by, and what is checked of it besides its shape:
  # that the seeded data reached it, so that a file of empty lists does not pass for a contract.
  @answers [
    {"session", "/api/session", nil},
    {"tickets", "/api/tickets?limit=200", ["tickets", 0, "number"]},
    {"ticket", "/api/tickets/#{@repository}/12", ["workloads", 0, "id"]},
    {"queue", "/api/queue", ["waiting", 0, "id"]},
    {"findings", "/api/tickets/#{@repository}/12/findings", nil},
    {"label_queue", "/api/labels/queue", nil},
    {"calibration", "/api/calibration", nil},
    {"schedule", "/api/schedule", nil},
    {"slo", "/api/slo", ["indicators", 0, "key"]},
    {"alerts", "/api/alerts", nil},
    {"trace", "/api/tickets/#{@repository}/12/trace", nil},
    {"attempt_diff",
     "/api/tickets/#{@repository}/12/attempts/diff?a=#{@implementation}&b=#{@review}", nil},
    {"fleet", "/api/fleet", nil},
    {"run", "/api/workloads/#{@implementation}", ["id"]},
    {"spend_days", "/api/spend/days?repository=#{@repository}&days=14", nil},
    {"spend_overview", "/api/spend/overview?days=28", ["days", 0, "totals"]},
    {"spend_merged", "/api/spend/merged?days=14", ["usd", "median"]},
    {"outcomes", "/api/outcomes?group=skill&days=28", nil},
    {"questions", "/api/questions", ["questions", 0, "question"]},
    {"account", "/api/workloads/#{@implementation}/account", ["account"]},
    {"gates", "/api/workloads/#{@implementation}/gates", ["gates", 0, "name"]},
    {"verdicts", "/api/tickets/#{@repository}/12/verdicts", ["verdicts", 0, "verdict"]},
    {"review_effort", "/api/tickets/#{@repository}/12/review-effort", nil},
    {"device_tokens", "/api/device-tokens", ["tokens", 0, "name"]},
    {"csrf", "/api/csrf", ["csrfToken"]}
  ]

  setup do
    start_supervised!(UsedStates)
    start_supervised!(ControlPlane.StandInSystems)
    StandInGitHubLogin.accept(%{"good" => "octocat"})

    saved =
      for key <- [:systems, :intake, :executor_link],
          do: {key, Application.fetch_env(:control_plane, key)}

    # The device tokens are served only where the control plane accepts executors.
    Application.put_env(:control_plane, :executor_link, enabled: true)

    Application.put_env(:control_plane, :systems, %{
      @repository => %{
        tracker: {ControlPlane.StandInTracker, @repository},
        code_host: {ControlPlane.StandInCodeHost, @repository}
      }
    })

    Application.put_env(:control_plane, :intake, repositories: [@repository])

    on_exit(fn ->
      Application.delete_env(:control_plane, :stand_in_logins)

      for {key, value} <- saved do
        case value do
          {:ok, value} -> Application.put_env(:control_plane, key, value)
          :error -> Application.delete_env(:control_plane, key)
        end
      end
    end)

    {:ok, %{record: token}} = ControlPlane.DeviceTokens.issue("octocat", "laptop")
    ControlPlane.DeviceTokens.seen(token)

    seed()
    :ok
  end

  for {name, path, present} <- @answers do
    test "the answer the dashboard reads as #{name} is as it was kept" do
      body = answer(unquote(path))
      assert_reached(unquote(name), body, unquote(present))
      keep_or_compare(unquote(name), body)
    end
  end

  test "every file kept is one the dashboard reads, so that none is left behind" do
    kept = @directory |> File.ls!() |> Enum.filter(&String.ends_with?(&1, ".json")) |> Enum.sort()
    expected = @answers |> Enum.map(fn {name, _, _} -> name <> ".json" end) |> Enum.sort()

    assert kept -- expected == [],
           "files with no answer to compare them with: #{inspect(kept -- expected)}"
  end

  # --- the world the answers are about ---

  defp make(id, number, extra, state, minutes) do
    {:ok, _} =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(number))
      |> Map.merge(extra)
      |> Workloads.create()

    at = DateTime.add(@base, minutes * 60, :second)

    ControlPlane.Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [state: state, inserted_at: at, updated_at: at]
    )

    id
  end

  defp events(id, kinds) do
    kinds
    |> Enum.with_index(1)
    |> Enum.each(fn {kind, sequence} ->
      {:ok, _} = Events.append(id, Fixtures.event(id, sequence, kind))
    end)
  end

  defp seed do
    make(@implementation, 12, %{}, "completed", 0)

    events(@implementation, [
      Fixtures.started(),
      Fixtures.workspace_ready(),
      Fixtures.gate_started("format"),
      Fixtures.gate_finished("format"),
      Fixtures.agent_message("Changed the parser and pushed."),
      Fixtures.finished()
    ])

    :ok =
      Workloads.keep_record(@implementation, %{
        "outcome" => "OUTCOME_COMPLETED",
        "gates" => [%{"name" => "format", "result" => %{"outcome" => "passed"}}],
        "finishedAt" => DateTime.utc_now() |> DateTime.to_iso8601(),
        "costs" => [
          %{"unit" => "COST_UNIT_USD", "source" => "SOURCE_REPORTED_BY_RUNTIME", "amount" => 0.5}
        ],
        "pullRequest" => %{"number" => "52", "url" => "https://github.com/#{@repository}/pull/52"}
      })

    # The pull request merged, so that what its ticket spent is in what the merged tickets cost.
    Repo.insert!(%ControlPlane.PullRequest{
      repository: @repository,
      number: 52,
      url: "https://github.com/#{@repository}/pull/52",
      state: "merged",
      checks: "passing",
      head_sha: String.duplicate("a", 40),
      changed_at: DateTime.utc_now(),
      refreshed_at: DateTime.utc_now()
    })

    make(@review, 12, %{"lens" => "spec"}, "running", 40)

    make(@asked, 20, %{}, "blocked", 10)

    :ok =
      Workloads.keep_record(@asked, %{
        "outcome" => "OUTCOME_BLOCKED",
        "question" =>
          "Which database should the guards be stored in?\nAbout: Guards survive a restart\nRecommended answer: Postgres."
      })

    make(@queued, 40, %{}, "queued", 20)

    for {id, trigger, verdict, status} <- [
          {@merged_verdict, "merged", "owed", "not_met"},
          {@scheduled_verdict, "scheduled", "met", "met"}
        ] do
      id =
        make(
          id,
          12,
          %{"completeness" => %{"trigger" => %{"kind" => trigger, "pullRequest" => "9"}}},
          "completed",
          if(trigger == "merged", do: 50, else: 60)
        )

      :ok =
        Workloads.keep_record(id, %{
          "completeness" => %{
            "verdict" => verdict,
            "requirements" => [%{"text" => "Guards parse", "status" => status}]
          }
        })
    end

    :ok
  end

  # --- asking the real router ---

  defp settings do
    Settings.build!(
      secret_key_base: @secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: ["octocat"],
      github: StandInGitHubLogin,
      session_ttl: 3600,
      poll_ms: 20
    )
  end

  defp answer(path) do
    conn =
      conn(:get, path)
      |> put_req_header("cookie", "heph_session=" <> Session.token("octocat", settings(), []))
      |> Router.call(Router.init(settings: settings()))

    assert conn.status == 200, "#{path} answered #{conn.status}: #{conn.resp_body}"
    Jason.decode!(conn.resp_body)
  end

  defp assert_reached(_name, _body, nil), do: :ok

  defp assert_reached(name, body, path) do
    found =
      Enum.reduce_while(path, body, fn
        key, acc when is_binary(key) and is_map(acc) -> {:cont, Map.get(acc, key)}
        index, acc when is_integer(index) and is_list(acc) -> {:cont, Enum.at(acc, index)}
        _, _ -> {:halt, nil}
      end)

    assert found != nil,
           "#{name} has nothing at #{inspect(path)}: the seeded data did not reach the answer"
  end

  # --- keeping, and comparing ---

  defp keep_or_compare(name, body) do
    file = Path.join(@directory, name <> ".json")
    Process.put(:contract_spans, %{})
    text = body |> stabilise() |> clock_free(name) |> pretty() |> Kernel.<>("\n")

    if System.get_env("UPDATE_CONTRACT") == "1" do
      File.mkdir_p!(@directory)
      File.write!(file, text)
    else
      assert File.exists?(file),
             "#{name}.json is not kept: run with UPDATE_CONTRACT=1 to write it, and commit it"

      assert File.read!(file) == text,
             "what the control plane sends as #{name} has changed from dashboard/src/contract/#{name}.json: " <>
               "run with UPDATE_CONTRACT=1 to write it again, then run the dashboard's tests"
    end
  end

  @uuid ~r/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/
  @span ~r/\A[0-9a-f]{16}\z/
  @moment ~r/\A\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)?\z/
  @day ~r/\A\d{4}-\d\d-\d\d\z/

  # What differs from one run to the next is put in one form: an id the database made, a time of day,
  # and a signed token. Everything else, the names, the order and the numbers, stays as it was sent.
  defp stabilise(value) when is_map(value),
    do: Map.new(value, fn {k, v} -> {k, stabilise_field(k, v)} end)

  defp stabilise(value) when is_list(value), do: Enum.map(value, &stabilise/1)

  defp stabilise(value) when is_binary(value) do
    cond do
      Regex.match?(@span, value) -> stable_span(value)
      Regex.match?(@uuid, value) -> Regex.replace(@uuid, value, &stable_uuid/1)
      Regex.match?(@moment, value) -> "2026-01-01T00:00:00Z"
      Regex.match?(@day, value) -> "2026-01-01"
      true -> value
    end
  end

  defp stabilise(value), do: value

  # The hours a ticket took to merge are counted from the day its pull request merged, which here
  # is the day the test runs, so the means and medians of the outcomes change with the clock.
  defp clock_free(body, "outcomes"), do: clock_free(body)
  defp clock_free(body, _name), do: body

  defp clock_free(%{} = map),
    do:
      Map.new(map, fn
        {k, v} when k in ["mean", "median"] and is_float(v) -> {k, 0.0}
        {k, v} -> {k, clock_free(v)}
      end)

  defp clock_free(list) when is_list(list), do: Enum.map(list, &clock_free/1)
  defp clock_free(value), do: value

  defp stabilise_field("csrfToken", _), do: "a-signed-token"
  defp stabilise_field(_key, value), do: stabilise(value)

  # The ids the test fixed are kept; the ones the database made are all the same one.
  defp stable_uuid(value) do
    if value in @fixed_ids, do: value, else: "00000000-0000-4000-8000-0000000000ff"
  end

  # A span's id is made from the ids of the run it is of, so it changes with them. It is named by when it was
  # first met, which keeps what a span refers to another by, and nothing else of it.
  defp stable_span(value) do
    known = Process.get(:contract_spans, %{})

    case known do
      %{^value => name} ->
        name

      _ ->
        name = "span-" <> String.pad_leading(Integer.to_string(map_size(known) + 1), 3, "0")
        Process.put(:contract_spans, Map.put(known, value, name))
        name
    end
  end

  # JSON with its keys in order, so that a file is the same whatever order the control plane built the map in.
  defp pretty(value), do: pretty(value, 0)

  defp pretty(map, depth) when is_map(map) and map_size(map) == 0 and depth >= 0, do: "{}"

  defp pretty(map, depth) when is_map(map) do
    inner = String.duplicate("  ", depth + 1)

    fields =
      map
      |> Enum.sort_by(&elem(&1, 0))
      |> Enum.map_join(",\n", fn {k, v} ->
        inner <> Jason.encode!(k) <> ": " <> pretty(v, depth + 1)
      end)

    "{\n" <> fields <> "\n" <> String.duplicate("  ", depth) <> "}"
  end

  defp pretty([], _), do: "[]"

  defp pretty(list, depth) when is_list(list) do
    inner = String.duplicate("  ", depth + 1)
    items = Enum.map_join(list, ",\n", fn v -> inner <> pretty(v, depth + 1) end)
    "[\n" <> items <> "\n" <> String.duplicate("  ", depth) <> "]"
  end

  defp pretty(scalar, _), do: Jason.encode!(scalar)
end
