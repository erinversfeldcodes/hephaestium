defmodule ControlPlane.FindingsTest do
  @moduledoc """
  Every finding a ticket's lenses made is kept: those read before a push and those of the
  reviews on the pull request, each with its lens, round and text, what became of it as far as
  the next reading says, and whether a person marked it wrong (#491). A lens's precision is
  read from them.
  """

  use ControlPlane.DataCase, async: false

  import Plug.Conn
  import Plug.Test
  import Ecto.Query

  alias ControlPlane.Api.{Csrf, Router, Session, Settings, UsedStates}
  alias ControlPlane.{Fixtures, Findings, Repo, Workload, Workloads}

  @person "octocat"
  @repo "erinversfeldcodes/gazebolang"
  @secret String.duplicate("k", 64)

  setup do
    start_supervised!(UsedStates)
    :ok
  end

  defp settings do
    Settings.build!(
      secret_key_base: @secret,
      client_id: "the-client-id",
      client_secret: "the-client-secret",
      base_url: "https://heph.test",
      allowed_logins: [@person],
      github: ControlPlane.StandInGitHubLogin,
      session_ttl: 3600
    )
  end

  defp finding(title, extra \\ %{}) do
    Map.merge(
      %{
        "lens" => "rust",
        "round" => 1,
        "title" => title,
        "severity" => "P1",
        "location" => "src/a.rs:4",
        "evidence" => "it shows",
        "revision" => "change it",
        "outcome" => "OUTCOME_UNSPECIFIED",
        "saidBy" => ""
      },
      extra
    )
  end

  # A run of ticket 12 that read its own change and kept these findings.
  defp ran_with(findings) do
    {:ok, created} = Workloads.create(Fixtures.workload())

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [state: "completed", record: %{"prepushFindings" => findings}]
    )

    created.id
  end

  # A review of the pull request, under a lens, that made these blocking findings.
  defp reviewed(lens, findings) do
    {:ok, created} =
      Fixtures.workload()
      |> Map.put("id", Ecto.UUID.generate())
      |> Map.put("review", %{"pullRequestNumber" => "52", "lens" => lens})
      |> Workloads.create()

    Repo.update_all(from(w in Workload, where: w.id == ^created.id),
      set: [
        state: "completed",
        record: %{"review" => %{"verdict" => "needs_revision", "findings" => findings}}
      ]
    )

    created.id
  end

  defp review_finding(title),
    do: %{
      "severity" => "P1",
      "blocking" => true,
      "title" => title,
      "evidence" => "e",
      "revision" => "r"
    }

  describe "what is kept of a ticket" do
    test "every finding read before the push, with its lens, round, text and outcome" do
      id =
        ran_with([
          finding("an unwrap", %{"outcome" => "OUTCOME_FIXED", "saidBy" => "the next reading"}),
          finding("a clone", %{"round" => 2})
        ])

      assert [fixed, open] = Findings.of_ticket(@repo, 12)
      assert %{workload: ^id, source: "before the push", lens: "rust", round: 1} = fixed
      assert fixed.title == "an unwrap" and fixed.evidence == "it shows"
      assert fixed.outcome == "fixed" and fixed.said_by == "the next reading"
      assert open.outcome == nil and open.round == 2
    end

    test "the findings of the reviews on the pull request, fixed when the next review stops raising them" do
      reviewed("rust", [review_finding("an unwrap"), review_finding("a clone")])
      reviewed("rust", [review_finding("a clone")])

      found = Findings.of_ticket(@repo, 12)

      assert Enum.map(found, &{&1.source, &1.title, &1.outcome}) == [
               {"review", "an unwrap", "fixed"},
               {"review", "a clone", "rejected"},
               {"review", "a clone", nil}
             ]
    end

    test "a review that failed or was not needed is not a round that found nothing" do
      reviewed("rust", [review_finding("an unwrap")])

      {:ok, failed} =
        Fixtures.workload()
        |> Map.put("id", Ecto.UUID.generate())
        |> Map.put("review", %{"pullRequestNumber" => "52", "lens" => "rust"})
        |> Workloads.create()

      Repo.update_all(from(w in Workload, where: w.id == ^failed.id), set: [state: "failed"])

      assert [%{title: "an unwrap", outcome: nil}] = Findings.of_ticket(@repo, 12)
    end

    test "a person marks one wrong, and is named; a second mark of the same finding changes nothing" do
      id = ran_with([finding("an unwrap")])
      [%{key: key}] = Findings.of_ticket(@repo, 12)

      assert :ok = Findings.mark(id, key, true, @person)
      assert :ok = Findings.mark(id, key, true, "someone-else")

      assert [%{wrong: %{by: @person}}] = Findings.of_ticket(@repo, 12)
      assert Repo.aggregate(from(m in "finding_marks", select: m.id), :count) == 1
    end

    test "a mark can be taken back" do
      id = ran_with([finding("an unwrap")])
      [%{key: key}] = Findings.of_ticket(@repo, 12)
      :ok = Findings.mark(id, key, true, @person)

      assert :ok = Findings.mark(id, key, false, @person)

      assert [%{wrong: nil}] = Findings.of_ticket(@repo, 12)
    end

    test "a finding that is not there cannot be marked" do
      id = ran_with([finding("an unwrap")])

      assert {:error, :unknown} = Findings.mark(id, "nonsense", true, @person)
      assert {:error, :unknown} = Findings.mark(Ecto.UUID.generate(), "x", true, @person)
    end
  end

  describe "a lens's precision" do
    test "counts what was raised, fixed, rejected and marked wrong, and gives the share not wrong" do
      id =
        ran_with([
          finding("a", %{"outcome" => "OUTCOME_FIXED", "saidBy" => "the next reading"}),
          finding("b", %{"outcome" => "OUTCOME_REJECTED", "saidBy" => "the next reading"}),
          finding("c"),
          finding("d")
        ])

      [_, %{key: key} | _] = Findings.of_ticket(@repo, 12)
      :ok = Findings.mark(id, key, true, @person)

      assert %{"rust" => rust} = Findings.precision(@repo)
      assert %{raised: 4, fixed: 1, rejected: 1, wrong: 1} = rust
      assert_in_delta rust.precision, 0.75, 1.0e-9
    end

    test "the findings of many tickets are read in a few queries, not a few for each" do
      for number <- 21..26 do
        {:ok, created} =
          Fixtures.workload() |> put_in(["ticket", "number"], number) |> Workloads.create()

        Repo.update_all(from(w in Workload, where: w.id == ^created.id),
          set: [state: "completed", record: %{"prepushFindings" => [finding("a"), finding("b")]}]
        )
      end

      test_pid = self()
      handler = {__MODULE__, System.unique_integer()}

      :telemetry.attach(
        handler,
        [:control_plane, :repo, :query],
        fn _event, _measurements, _meta, _config -> send(test_pid, :query) end,
        nil
      )

      try do
        assert %{"rust" => %{raised: 12}} = Findings.precision(@repo)
      after
        :telemetry.detach(handler)
      end

      queries = Stream.repeatedly(fn -> receive do: (:query -> :query), after: (0 -> nil) end)
      assert Enum.count(Enum.take_while(queries, & &1)) <= 3
    end

    test "a lens that raised nothing has no precision to give" do
      ran_with([])

      assert Findings.precision(@repo) == %{}
    end
  end

  describe "through the API" do
    defp request(method, path, body \\ nil, opts \\ []) do
      conn =
        conn(method, path, body && Jason.encode!(body))
        |> put_req_header("content-type", "application/json")

      cookies =
        conn(:get, "/")
        |> Session.start(@person, settings(), "token")
        |> then(fn c -> for {name, %{value: value}} <- c.resp_cookies, do: "#{name}=#{value}" end)
        |> Enum.join("; ")

      conn =
        cond do
          opts[:session] == false ->
            conn

          opts[:csrf] == false ->
            put_req_header(conn, "cookie", cookies)

          true ->
            conn
            |> put_req_header("cookie", cookies)
            |> put_req_header("x-csrf-token", Csrf.token(settings(), @person))
        end

      Router.call(conn, Router.init(settings: settings()))
    end

    test "the findings are read behind the login, and a mark needs the session and the token" do
      id = ran_with([finding("an unwrap")])

      assert request(:get, "/api/tickets/erinversfeldcodes/gazebolang/12/findings", nil,
               session: false
             ).status == 401

      conn = request(:get, "/api/tickets/erinversfeldcodes/gazebolang/12/findings")
      assert conn.status == 200

      assert %{"findings" => [%{"title" => "an unwrap", "key" => key, "wrong" => nil}]} =
               Jason.decode!(conn.resp_body)

      body = %{"workload" => id, "key" => key, "wrong" => true}
      assert request(:post, "/api/findings/mark", body, session: false).status == 401
      assert request(:post, "/api/findings/mark", body, csrf: false).status == 403
      assert request(:post, "/api/findings/mark", body).status == 200

      conn = request(:get, "/api/tickets/erinversfeldcodes/gazebolang/12/findings")
      assert %{"findings" => [%{"wrong" => %{"by" => @person}}]} = Jason.decode!(conn.resp_body)

      assert request(:post, "/api/findings/mark", %{body | "key" => "nonsense"}).status == 404
    end

    test "the soak report is read behind the login, and says it does not pass with no runs" do
      assert request(:get, "/api/soak?hours=24&slots=2", nil, session: false).status == 401

      conn = request(:get, "/api/soak?hours=24&slots=2")

      assert conn.status == 200
      assert %{"passes" => false, "runs" => 0, "why" => [_ | _]} = Jason.decode!(conn.resp_body)
      assert request(:get, "/api/soak?hours=0").status == 400
    end

    test "a lens's precision is read behind the login" do
      ran_with([finding("an unwrap")])

      assert request(:get, "/api/lenses/precision?repository=#{@repo}", nil, session: false).status ==
               401

      conn = request(:get, "/api/lenses/precision?repository=#{@repo}")
      assert %{"lenses" => %{"rust" => %{"raised" => 1}}} = Jason.decode!(conn.resp_body)
    end
  end
end
