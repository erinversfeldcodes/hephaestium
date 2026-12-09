defmodule ControlPlane.ExportTest do
  @moduledoc """
  The export: runs, the skills they loaded, findings, verdicts and spend rows as one table
  each, joinable on the workload's id and the ticket's key, behind the login, bounded in what
  one request may ask for, and with the agent's words left out unless they are asked for.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Test
  import Plug.Conn
  import Ecto.Query, only: [from: 2]
  import ControlPlane.ApiClient, only: [json: 1]

  alias ControlPlane.Api.{Router, Session, Settings, UsedStates}
  alias ControlPlane.{Fixtures, PullRequest, Workload, Workloads}

  @secret String.duplicate("k", 64)
  @sentinel "payroll_sentinel_text"

  defp settings do
    Settings.build!(
      secret_key_base: @secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: ["octocat"],
      github: ControlPlane.StandInGitHubLogin,
      session_ttl: 3600,
      poll_ms: 20
    )
  end

  setup do
    start_supervised!(UsedStates)
    :ok
  end

  defp get_export(query, signed_in \\ true) do
    conn = conn(:get, "/api/export" <> query)

    conn =
      if signed_in,
        do:
          put_req_header(conn, "cookie", "heph_session=" <> Session.token("octocat", settings())),
        else: conn

    Router.call(conn, Router.init(settings: settings()))
  end

  # A small CSV reader, so a test sees what a spreadsheet would: quoted cells, doubled quotes,
  # and new lines inside a cell.
  defp parse(body) do
    body |> String.to_charlist() |> cells([], [], [], false) |> Enum.reverse()
  end

  defp cells([], cell, row, rows, _quoted), do: finish(cell, row, rows)

  defp cells([?", ?" | rest], cell, row, rows, true),
    do: cells(rest, [?" | cell], row, rows, true)

  defp cells([?" | rest], cell, row, rows, true), do: cells(rest, cell, row, rows, false)

  defp cells([char | rest], cell, row, rows, true),
    do: cells(rest, [char | cell], row, rows, true)

  defp cells([?" | rest], cell, row, rows, false), do: cells(rest, cell, row, rows, true)

  defp cells([?, | rest], cell, row, rows, false),
    do: cells(rest, [], [done(cell) | row], rows, false)

  defp cells([?\r, ?\n | rest], cell, row, rows, false),
    do: cells(rest, [], [], [Enum.reverse([done(cell) | row]) | rows], false)

  defp cells([char | rest], cell, row, rows, false),
    do: cells(rest, [char | cell], row, rows, false)

  defp finish([], [], rows), do: rows
  defp finish(cell, row, rows), do: [Enum.reverse([done(cell) | row]) | rows]

  defp done(cell), do: cell |> Enum.reverse() |> List.to_string()

  defp table(conn) do
    [header | rows] = parse(conn.resp_body)
    Enum.map(rows, &Map.new(Enum.zip(header, &1)))
  end

  defp header(conn), do: conn.resp_body |> parse() |> hd()

  # A workload of a ticket, made `ago` seconds ago, in the state and with the record given.
  defp run(ticket, opts \\ []) do
    id = Ecto.UUID.generate()

    document =
      Fixtures.workload(id)
      |> put_in(["ticket", "number"], Integer.to_string(ticket))
      |> Map.merge(opts[:document] || %{})

    {:ok, _} = Workloads.create(document)
    at = DateTime.add(DateTime.utc_now(), -(opts[:ago] || 60), :second)

    Repo.update_all(from(w in Workload, where: w.id == ^id),
      set: [
        state: opts[:state] || "completed",
        reason: opts[:reason],
        inserted_at: at,
        finished_at: at,
        started_at: at
      ]
    )

    if opts[:record], do: Workloads.keep_record(id, opts[:record])
    id
  end

  @skills [
    %{"name" => "tdd", "sha256" => "abc", "use" => "USE_REQUIRED"},
    %{"name" => "refactor", "sha256" => "def", "use" => "USE_OFFERED"}
  ]

  defp review_record(findings, verdict \\ "needs_revision") do
    %{
      "review" => %{
        "lens" => "elixir",
        "commit" => String.duplicate("b", 40),
        "verdict" => verdict,
        "findings" => findings
      }
    }
  end

  defp finding(title) do
    %{
      "severity" => "P1",
      "blocking" => true,
      "title" => title,
      "evidence" => "\e[31m#{@sentinel}\e[0m in lib/a.ex",
      "revision" => "Fix it",
      "location" => %{"path" => "lib/a.ex", "line" => 12.0}
    }
  end

  describe "who may ask" do
    test "a request without a session is 401" do
      assert get_export("?table=runs", false).status == 401
    end

    test "is a read: a POST is 405" do
      conn =
        conn(:post, "/api/export?table=runs")
        |> put_req_header("cookie", "heph_session=" <> Session.token("octocat", settings()))
        |> Router.call(Router.init(settings: settings()))

      assert conn.status == 405
    end
  end

  describe "what may be asked" do
    test "a table, a format, a range and a limit that are not valid are 400, never an error" do
      for query <- [
            "",
            "?table=nothing",
            "?table=runs&format=xml",
            "?table=runs&days=0",
            "?table=runs&days=32",
            "?table=runs&limit=0",
            "?table=runs&limit=5001",
            "?table=runs&from=yesterday",
            "?table=runs&from=2026-12-02&to=2026-12-01",
            "?table=runs&from=2026-10-01&to=2026-12-01",
            "?table=runs&after=not-a-cursor",
            "?table=runs&include=everything"
          ] do
        assert get_export(query).status == 400, "#{query} was not refused"
      end
    end
  end

  describe "runs" do
    test "are CSV by default, one row each, with the ids a join needs" do
      id = run(12, record: %{"modelsAnswered" => ["m-one", "m-two"]})

      conn = get_export("?table=runs")

      assert conn.status == 200
      assert get_resp_header(conn, "content-type") == ["text/csv; charset=utf-8"]
      assert get_resp_header(conn, "content-disposition") != []

      assert [row] = table(conn)
      assert row["workload_id"] == id
      assert row["repository"] == "erinversfeldcodes/gazebolang"
      assert row["ticket_number"] == "12"
      assert row["ticket_key"] == "erinversfeldcodes/gazebolang#12"
      assert row["kind"] == "implementation"
      assert row["state"] == "completed"
      assert row["models_answered"] == "m-one;m-two"
    end

    test "carry the state of the base's checks of the merged change, and say when the run is left out for it" do
      for {number, state, base} <- [
            {61, "merged", "red"},
            {62, "merged", "green"},
            {63, "merged", nil},
            {64, "open", "red"}
          ] do
        Repo.insert!(%PullRequest{
          repository: "erinversfeldcodes/gazebolang",
          number: number,
          url: "https://github.com/erinversfeldcodes/gazebolang/pull/#{number}",
          state: state,
          checks: "passing",
          head_sha: "a",
          base_checks: base,
          changed_at: DateTime.utc_now(),
          refreshed_at: DateTime.utc_now()
        })

        run(number, record: %{"pullRequest" => %{"number" => Integer.to_string(number)}})
      end

      run(65)

      rows = table(get_export("?table=runs")) |> Map.new(&{&1["ticket_number"], &1})

      assert %{"base_checks" => "red", "left_out_for_base" => "true"} = rows["61"]
      assert %{"base_checks" => "green", "left_out_for_base" => "false"} = rows["62"]
      assert %{"base_checks" => "unknown", "left_out_for_base" => "false"} = rows["63"]
      assert %{"base_checks" => "", "left_out_for_base" => "false"} = rows["64"]
      assert %{"base_checks" => "", "left_out_for_base" => "false"} = rows["65"]
    end

    test "a ticket kept under a tracker's own key is joined by that key" do
      id = run(13, document: %{"ticket" => %{"number" => "13", "key" => "PAY-7"}})

      assert [row] = table(get_export("?table=runs"))
      assert row["workload_id"] == id
      assert row["ticket_key"] == "PAY-7"
    end

    test "are JSON when asked, with the columns and the rows" do
      id = run(12)

      body = json(get_export("?table=runs&format=json"))

      assert body["table"] == "runs"
      assert "workload_id" in body["columns"]
      assert [%{"workload_id" => ^id, "ticket_number" => 12}] = body["rows"]
      assert body["next"] == nil
    end

    test "leave out a failed run's reason unless the agent's text is asked for" do
      run(12, state: "failed", reason: "gate test failed: #{@sentinel}")

      refute get_export("?table=runs").resp_body =~ @sentinel
      refute "reason" in header(get_export("?table=runs"))

      asked = get_export("?table=runs&include=agent_text")
      assert [%{"reason" => reason}] = table(asked)
      assert reason =~ @sentinel
    end

    test "count the subagents a run started, and list what it reached only when the agent's text is asked for" do
      run(12,
        record: %{
          "subagentsStarted" => 2,
          "reached" => [
            %{"kind" => "search", "target" => "ecto upsert #{@sentinel}"},
            %{"kind" => "fetch", "target" => "https://hexdocs.pm/ecto/Ecto.Repo.html"}
          ]
        }
      )

      plain = get_export("?table=runs")
      refute plain.resp_body =~ @sentinel
      refute "reached" in header(plain)
      assert [%{"subagents_started" => "2"}] = table(plain)

      assert [%{"reached" => reached}] = table(get_export("?table=runs&include=agent_text"))

      assert reached ==
               "search: ecto upsert #{@sentinel};fetch: https://hexdocs.pm/ecto/Ecto.Repo.html"

      assert [%{"subagents_started" => 2, "reached" => [first, _]}] =
               get_export("?table=runs&format=json&include=agent_text")
               |> json()
               |> Map.get("rows")

      assert first == "search: ecto upsert #{@sentinel}"
    end

    test "leave a run made before the fields were written blank, and one that reached nothing at none" do
      old = run(12, record: %{"outcome" => "OUTCOME_COMPLETED"})

      Repo.update_all(from(w in Workload, where: w.id == ^old),
        set: [inserted_at: ~U[2026-11-01 08:00:00Z]]
      )

      run(13, record: %{"outcome" => "OUTCOME_COMPLETED"})

      rows = table(get_export("?table=runs&include=agent_text"))
      by_ticket = Map.new(rows, &{&1["ticket_number"], &1})

      assert by_ticket["12"]["subagents_started"] in [nil, ""]
      assert by_ticket["12"]["reached"] in [nil, ""]
      assert by_ticket["13"]["subagents_started"] == "0"
      assert by_ticket["13"]["reached"] in [nil, ""]
    end

    test "guard a cell that starts like a formula, so a spreadsheet does not run it" do
      run(12, state: "failed", reason: "=HYPERLINK(\"http://x\")")

      assert [%{"reason" => reason}] = table(get_export("?table=runs&include=agent_text"))
      assert reason == "'=HYPERLINK(\"http://x\")"
    end

    test "guard each character a spreadsheet reads as the start of a formula, not only the first two" do
      # Written straight to the CSV: a tab or a return at the start of agent text is trimmed
      # before it gets here, but a cell that reaches the writer is guarded whatever it starts with.
      starts = ["@SUM(1+1)", "+1+cmd", "\tcmd", "\rcmd", "=1+1", "-1+cmd"]

      csv =
        ControlPlane.Export.Csv.render(%{columns: [:cell], rows: Enum.map(starts, &%{cell: &1})})
        |> IO.iodata_to_binary()

      for text <- starts do
        guarded = "'" <> text
        quoted = if String.contains?(guarded, "\r"), do: "\"" <> guarded <> "\"", else: guarded
        assert csv =~ quoted, "#{inspect(text)} was not guarded"
      end
    end

    test "guard a formula in a cell that also needs quoting for its comma" do
      run(12, state: "failed", reason: "=A1,B1")

      assert [%{"reason" => "'=A1,B1"}] = table(get_export("?table=runs&include=agent_text"))
    end

    test "leave a negative number as a number, and still guard text that only begins like one" do
      run(12, state: "failed", reason: "-5")
      run(13, state: "failed", reason: "-1+cmd|' /C calc'!A0")

      reasons =
        for %{"reason" => reason} <- table(get_export("?table=runs&include=agent_text")),
            do: reason

      assert "-5" in reasons
      assert "'-1+cmd|' /C calc'!A0" in reasons
    end
  end

  describe "skills, findings, verdicts and spend" do
    setup do
      id =
        run(12,
          record:
            Map.merge(
              review_record([finding("Unwrap on a Result")]),
              %{
                "skills" => @skills,
                "costs" => [%{"unit" => "COST_UNIT_USD", "amount" => 0.5}]
              }
            ),
          document: %{"review" => %{"lens" => "elixir"}}
        )

      %{id: id}
    end

    test "skills: one row for each skill a run loaded, by the run's id", %{id: id} do
      rows = table(get_export("?table=skills"))

      assert Enum.map(rows, & &1["skill"]) |> Enum.sort() == ["refactor", "tdd"]
      assert Enum.all?(rows, &(&1["workload_id"] == id and &1["ticket_number"] == "12"))
      assert Enum.find(rows, &(&1["skill"] == "tdd"))["use"] == "required"
    end

    test "findings: where, how bad and whether it blocks, and none of the text", %{id: id} do
      conn = get_export("?table=findings")

      assert [row] = table(conn)
      assert row["workload_id"] == id
      assert row["lens"] == "elixir"
      assert row["severity"] == "P1"
      assert row["blocking"] == "true"
      assert row["path"] == "lib/a.ex"
      assert row["line"] == "12"
      assert row["finding_key"] =~ ~r/^[0-9a-f]{16}$/
      refute conn.resp_body =~ @sentinel
      refute conn.resp_body =~ "Unwrap on a Result"
      refute conn.resp_body =~ "Fix it"
      refute Enum.any?(header(conn), &(&1 in ["title", "evidence", "revision"]))
    end

    test "findings: with the agent's text asked for, it is there and cleaned of escapes" do
      assert [row] = table(get_export("?table=findings&include=agent_text"))

      assert row["title"] == "Unwrap on a Result"
      assert row["evidence"] == "#{@sentinel} in lib/a.ex"
      assert row["revision"] == "Fix it"
    end

    test "verdicts: a lens's verdict and a completeness verdict, each with its run's id", %{
      id: id
    } do
      completeness =
        run(12,
          record: %{
            "completeness" => %{
              "verdict" => "complete",
              "requirements" => [
                %{"text" => "needs #{@sentinel}", "status" => "met", "evidence" => %{}},
                %{"text" => "and more", "status" => "unmet", "evidence" => %{}}
              ]
            }
          }
        )

      conn = get_export("?table=verdicts")
      rows = table(conn)

      assert %{"verdict" => "needs_revision", "lens" => "elixir"} =
               Enum.find(rows, &(&1["workload_id"] == id and &1["kind"] == "review"))

      assert %{"verdict" => "complete", "requirements_met" => "1", "requirements_total" => "2"} =
               Enum.find(
                 rows,
                 &(&1["workload_id"] == completeness and &1["kind"] == "completeness")
               )

      refute conn.resp_body =~ @sentinel
      assert get_export("?table=verdicts&include=agent_text").resp_body =~ @sentinel
    end

    test "spend: the ledger's rows, in their own units, by the run's id", %{id: id} do
      assert [row] = table(get_export("?table=spend"))

      assert row["workload_id"] == id
      assert row["ticket_number"] == "12"
      assert row["ticket_key"] == "erinversfeldcodes/gazebolang#12"
      assert row["unit"] == "usd"
      assert row["amount"] == "0.5"
      assert row["kind"] == "review"
    end

    test "every table joins to runs on the workload id", %{id: id} do
      runs = table(get_export("?table=runs")) |> Enum.map(& &1["workload_id"])
      assert id in runs

      for name <- ~w(skills findings verdicts spend) do
        ids = table(get_export("?table=#{name}")) |> Enum.map(& &1["workload_id"])
        assert ids != [], "#{name} has no rows"
        assert Enum.all?(ids, &(&1 in runs)), "#{name} has a row that is no run's"
      end
    end
  end

  describe "the size of one request" do
    test "a day range keeps out what is outside it" do
      inside = run(12, ago: 3_600)
      _older = run(13, ago: 3 * 86_400)

      assert [%{"workload_id" => ^inside}] = table(get_export("?table=runs&days=1"))
      assert length(table(get_export("?table=runs&days=5"))) == 2
    end

    test "dates give the range, the last day included" do
      old = run(12, ago: 10 * 86_400)
      # The day is the one the run was made on, read back, and not worked out again from a later
      # clock that midnight may have moved past.
      day = ControlPlane.Workloads.get(old).inserted_at |> DateTime.to_date() |> to_string()

      assert [%{"workload_id" => ^old}] = table(get_export("?table=runs&from=#{day}&to=#{day}"))
    end

    test "a row cap says it stopped and where to go on, and going on reads the rest once" do
      ids = for n <- 1..5, do: run(n, ago: 1_000 - n)

      first = get_export("?table=runs&limit=2&format=json")
      body = json(first)

      assert length(body["rows"]) == 2
      assert is_binary(body["next"])
      assert get_resp_header(first, "x-next-cursor") == [body["next"]]

      pages =
        Stream.unfold(body, fn
          nil ->
            nil

          page ->
            next =
              if page["next"],
                do: json(get_export("?table=runs&limit=2&format=json&after=#{page["next"]}")),
                else: nil

            {page, next}
        end)
        |> Enum.to_list()

      seen = pages |> Enum.flat_map(& &1["rows"]) |> Enum.map(& &1["workload_id"])
      assert Enum.sort(seen) == Enum.sort(ids)
      assert length(pages) == 3
      assert List.last(pages)["next"] == nil
    end

    test "a cap exactly the rows there are says nothing was left" do
      for n <- 1..3, do: run(n)

      body = json(get_export("?table=runs&limit=3&format=json"))

      assert length(body["rows"]) == 3
      assert body["next"] == nil

      conn = get_export("?table=runs&limit=3")
      assert get_resp_header(conn, "x-next-cursor") == []
    end

    test "a cap one less than the rows there are says where to go on" do
      for n <- 1..3, do: run(n)

      assert is_binary(json(get_export("?table=runs&limit=2&format=json"))["next"])
    end

    test "a CSV says the same in a header" do
      for n <- 1..3, do: run(n)

      conn = get_export("?table=runs&limit=2")
      assert [cursor] = get_resp_header(conn, "x-next-cursor")
      assert length(table(conn)) == 2

      rest = get_export("?table=runs&limit=2&after=#{cursor}")
      assert get_resp_header(rest, "x-next-cursor") == []
      assert length(table(rest)) == 1
    end

    test "a cap that falls inside a run's skills goes on from the next skill" do
      id = run(12, record: %{"skills" => @skills})
      _other = run(13, record: %{"skills" => [%{"name" => "third", "use" => "USE_OFFERED"}]})

      first = json(get_export("?table=skills&limit=1&format=json"))
      second = json(get_export("?table=skills&limit=1&format=json&after=#{first["next"]}"))
      third = json(get_export("?table=skills&limit=1&format=json&after=#{second["next"]}"))

      names = Enum.map([first, second, third], fn page -> hd(page["rows"])["skill"] end)
      assert Enum.sort(names) == ["refactor", "tdd", "third"]
      assert Enum.count(first["rows"] ++ second["rows"], &(&1["workload_id"] == id)) == 2
      assert third["next"] == nil
    end
  end
end
