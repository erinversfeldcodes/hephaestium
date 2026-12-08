defmodule ControlPlane.Export do
  @moduledoc """
  The record as tables a person can load into a spreadsheet or a database: runs, the skills
  they loaded, findings, verdicts and spend rows. Each table is read on its own and every row
  carries the keys the others do, so they join:

    * `workload_id`: the run, the same in every table;
    * `ticket_key`: the ticket, the tracker's own key where it has one (a Jira key, say) and
      `owner/name#number` otherwise, so two repositories' ticket 12 are not one ticket;
    * `repository` and `ticket_number`, for a join that wants them apart.

  What an agent wrote is left out. A run's reason, a finding's title, evidence and revision, a
  review's notes and what a requirement says are columns only when `include=agent_text` is
  asked for, and then they are as the agent-text reads give them, cleaned of terminal escapes.
  Both repositories are public, so the export is served only behind the login.

  One request is bounded: a range of at most 31 days, and at most a stated number of rows.
  A request that stopped at the row cap says where to go on, as a cursor to give back as
  `after`; going on from it reads every row once, in the order the rows were made.
  """

  import Ecto.Query

  alias ControlPlane.Api.Params

  alias ControlPlane.{
    Account,
    Diagnoses,
    Finding,
    Repo,
    SpendEntry,
    Workload,
    WorkloadView,
    Workloads
  }

  @max_days 31
  @default_limit 1_000
  @max_limit 5_000
  # How many workloads are read at a time while a page of rows is filled.
  @chunk 200

  @tables ~w(runs skills findings verdicts spend)

  @keys [:workload_id, :repository, :ticket_number, :ticket_key]

  @columns %{
    "runs" =>
      @keys ++
        [
          :parent_id,
          :kind,
          :lens,
          :state,
          :runtime,
          :model_given,
          :models_answered,
          :created_at,
          :started_at,
          :finished_at,
          :settled_at,
          :athenaeum_tag,
          :executor_commit,
          :completeness_verdict,
          :pull_request_number,
          :pull_request_commit
        ],
    "skills" => @keys ++ [:skill, :sha256, :use],
    "findings" =>
      @keys ++
        [
          :source,
          :lens,
          :round,
          :finding_key,
          :severity,
          :blocking,
          :path,
          :line,
          :outcome
        ],
    "verdicts" =>
      @keys ++
        [
          :kind,
          :lens,
          :verdict,
          :commit,
          :at,
          :findings,
          :blocking_findings,
          :requirements_met,
          :requirements_total
        ],
    "spend" =>
      [:id | @keys] ++
        [
          :epic_number,
          :pull_request_number,
          :branch,
          :step,
          :kind,
          :lens,
          :round,
          :unit,
          :source,
          :amount,
          :input,
          :output,
          :cache_creation,
          :cache_read,
          :runtime,
          :model,
          :occurred_at
        ]
  }

  # What an agent wrote, by table: columns added only when it is asked for.
  @agent_columns %{
    "runs" => [:reason, :question, :diagnosis, :account],
    "skills" => [],
    "findings" => [:title, :evidence, :revision],
    "verdicts" => [:notes, :requirements],
    "spend" => []
  }

  # The parts of a workload's two documents each table reads: the documents are large.
  @parts %{
    "runs" => [
      workload: ["ticket", "runtime"],
      present: ["revision", "review", "completeness", "gap"],
      record: [
        "modelsAnswered",
        "completeness",
        "pullRequest",
        "provenance",
        "question",
        "diagnosis"
      ]
    ],
    "skills" => [workload: ["ticket"], present: [], record: ["skills"]],
    "findings" => [
      workload: ["ticket", "review"],
      present: [],
      record: ["prepushFindings", "review"]
    ],
    "verdicts" => [
      workload: ["ticket", "review"],
      present: [],
      record: ["review", "completeness"]
    ]
  }

  @type request :: %{
          table: String.t(),
          format: :csv | :json,
          from: DateTime.t(),
          to: DateTime.t(),
          limit: pos_integer(),
          after: nil | {DateTime.t(), Ecto.UUID.t(), non_neg_integer()},
          agent_text: boolean()
        }

  @doc "The tables there are."
  @spec tables() :: [String.t()]
  def tables, do: @tables

  @doc "The most days one request may cover."
  @spec max_days() :: pos_integer()
  def max_days, do: @max_days

  @doc """
  What a request asks for, from its query parameters, or why it cannot be answered. The range
  is `days` ending now (one day when nothing is said), or `from` and `to` as dates with the last
  day included; it is at most #{@max_days} days.
  """
  @spec request(map(), DateTime.t()) :: {:ok, request()} | {:error, String.t()}
  def request(params, now \\ DateTime.utc_now()) do
    with {:ok, table} <-
           one_of(params["table"], @tables, "table is one of #{Enum.join(@tables, ", ")}"),
         {:ok, format} <- format(params["format"]),
         {:ok, {from, to}} <- range(params, now),
         {:ok, limit} <- limit(params["limit"]),
         {:ok, position} <- cursor(params["after"]),
         {:ok, agent_text} <- include(params["include"]) do
      {:ok,
       %{
         table: table,
         format: format,
         from: from,
         to: to,
         limit: limit,
         after: position,
         agent_text: agent_text
       }}
    end
  end

  defp one_of(value, allowed, message) do
    if value in allowed, do: {:ok, value}, else: {:error, message}
  end

  defp format(nil), do: {:ok, :csv}
  defp format("csv"), do: {:ok, :csv}
  defp format("json"), do: {:ok, :json}
  defp format(_), do: {:error, "format is csv or json"}

  defp include(nil), do: {:ok, false}
  defp include("agent_text"), do: {:ok, true}
  defp include(_), do: {:error, "include is agent_text, or left out"}

  defp limit(nil), do: {:ok, @default_limit}

  defp limit(text) do
    case Params.integer(to_string(text), 1..@max_limit) do
      {:ok, number} -> {:ok, number}
      :error -> {:error, "limit is a whole number from 1 to #{@max_limit}"}
    end
  end

  defp range(%{"from" => _} = params, now), do: dated(params, now)
  defp range(%{"to" => _} = params, now), do: dated(params, now)

  defp range(params, now) do
    case params["days"] do
      nil -> {:ok, {DateTime.add(now, -86_400, :second), now}}
      text -> days(text, now)
    end
  end

  defp days(text, now) do
    case Params.integer(to_string(text), 1..@max_days) do
      {:ok, days} -> {:ok, {DateTime.add(now, -days * 86_400, :second), now}}
      :error -> {:error, "days is a whole number from 1 to #{@max_days}"}
    end
  end

  defp dated(params, now) do
    today = DateTime.to_date(now)

    with {:ok, last} <- date(params["to"], today),
         {:ok, first} <- date(params["from"], last) do
      cond do
        Date.compare(first, last) == :gt ->
          {:error, "from is not after to"}

        Date.diff(last, first) + 1 > @max_days ->
          {:error, "the range is at most #{@max_days} days"}

        true ->
          {:ok, {midnight(first), midnight(Date.add(last, 1))}}
      end
    end
  end

  defp date(nil, default), do: {:ok, default}

  defp date(text, _default) do
    case Date.from_iso8601(to_string(text)) do
      {:ok, date} -> {:ok, date}
      _ -> {:error, "from and to are dates, as 2026-12-01"}
    end
  end

  defp midnight(date), do: DateTime.new!(date, ~T[00:00:00.000000], "Etc/UTC")

  defp cursor(nil), do: {:ok, nil}

  defp cursor(text) do
    with {:ok, decoded} <- Base.url_decode64(to_string(text), padding: false),
         [at, id, n] <- String.split(decoded, "|"),
         {:ok, at, 0} <- DateTime.from_iso8601(at),
         {:ok, id} <- Ecto.UUID.cast(id),
         {n, ""} when n >= 0 <- Integer.parse(n) do
      {:ok, {at, id, n}}
    else
      _ -> {:error, "after is a cursor this export gave"}
    end
  end

  defp encode({at, id, n}),
    do: Base.url_encode64("#{DateTime.to_iso8601(at)}|#{id}|#{n}", padding: false)

  @doc """
  One page of a table: its columns, its rows as maps, and the cursor to go on from (nil when
  this page reaches the end of the range).
  """
  @spec page(request()) :: %{
          table: String.t(),
          columns: [atom()],
          rows: [map()],
          next: nil | String.t()
        }
  def page(%{table: table} = request) do
    columns = @columns[table] ++ if(request.agent_text, do: @agent_columns[table], else: [])

    {rows, next} =
      case table do
        "spend" -> spend_rows(request)
        _ -> workload_rows(request)
      end

    %{
      table: table,
      columns: columns,
      rows: Enum.map(rows, &Map.take(&1, columns)),
      next: next && encode(next)
    }
  end

  # Rows of a table made from workloads: one workload gives none, one or several, each with its
  # place (the workload's made-at time and id, and which of its rows it is), so that a page that
  # ends inside a workload goes on from the next row of it.
  defp workload_rows(request) do
    {position, skip} =
      case request.after do
        nil -> {nil, 0}
        {at, id, n} -> {{at, id}, n}
      end

    taken =
      Stream.resource(
        fn -> {position, true} end,
        fn
          :done ->
            {:halt, :done}

          {position, inclusive} ->
            batch =
              Workloads.between(
                request.from,
                request.to,
                position,
                inclusive,
                @chunk,
                @parts[request.table]
              )

            case List.last(batch) do
              nil -> {:halt, :done}
              _ when length(batch) < @chunk -> {batch, :done}
              last -> {batch, {{last.inserted_at, last.id}, false}}
            end
        end,
        fn _ -> :ok end
      )
      |> Stream.flat_map(fn workload ->
        workload
        |> workload_table(request)
        |> Enum.with_index()
        |> Enum.map(fn {row, n} -> {{workload.inserted_at, workload.id, n}, row} end)
      end)
      |> Stream.reject(fn {{at, id, n}, _} -> position == {at, id} and n < skip end)
      |> Enum.take(request.limit + 1)

    split(taken, request.limit)
  end

  defp split(taken, limit) do
    {rows, rest} = Enum.split(taken, limit)

    next =
      case rest do
        [{place, _} | _] -> place
        [] -> nil
      end

    {Enum.map(rows, &elem(&1, 1)), next}
  end

  defp workload_table(workload, %{table: "runs"} = request),
    do: [run(workload, request.agent_text)]

  defp workload_table(workload, %{table: "skills"}), do: skills(workload)

  defp workload_table(workload, %{table: "findings"} = request),
    do: findings(workload, request.agent_text)

  defp workload_table(workload, %{table: "verdicts"} = request),
    do: verdicts(workload, request.agent_text)

  # The keys every row of a workload carries.
  defp keys(%Workload{} = w) do
    ticket = w.workload["ticket"] || %{}

    %{
      workload_id: w.id,
      repository: w.repository,
      ticket_number: w.ticket_number,
      ticket_key: ticket_key(w.repository, w.ticket_number, ticket["key"])
    }
  end

  defp ticket_key(repository, number, key) when key in [nil, ""], do: "#{repository}##{number}"
  defp ticket_key(_repository, _number, key), do: key

  defp run(%Workload{} = w, agent_text) do
    record = w.record || %{}
    document = w.workload || %{}
    provenance = record["provenance"] || %{}
    pull = record["pullRequest"] || %{}

    row =
      Map.merge(keys(w), %{
        parent_id: w.parent_id,
        kind: ControlPlane.WorkloadKind.of(document),
        lens: get_in(document, ["review", "lens"]),
        state: w.state,
        runtime: ControlPlane.Ledger.runtime(document),
        model_given: blank(get_in(document, ["runtime", "model"])),
        models_answered: record["modelsAnswered"],
        created_at: w.inserted_at,
        started_at: w.started_at,
        finished_at: w.finished_at,
        settled_at: w.settled_at,
        athenaeum_tag: blank(provenance["athenaeumTag"]),
        executor_commit: blank(provenance["executorCommit"]),
        completeness_verdict: get_in(record, ["completeness", "verdict"]),
        pull_request_number: pull["number"],
        pull_request_commit: blank(pull["commit"])
      })

    if agent_text do
      Map.merge(row, %{
        reason: text(w.reason),
        question: text(record["question"]),
        diagnosis: text(Diagnoses.said(w)),
        account: text(Account.last_message(w.id))
      })
    else
      row
    end
  end

  defp skills(%Workload{record: %{"skills" => skills}} = w) when is_list(skills) do
    for %{"name" => name} = skill <- skills do
      Map.merge(keys(w), %{
        skill: name,
        sha256: blank(skill["sha256"]),
        use:
          skill["use"]
          |> to_string()
          |> String.replace_prefix("USE_", "")
          |> String.downcase()
          |> blank()
      })
    end
  end

  defp skills(_), do: []

  # The findings a run made: those its lenses made on its own change before the push, and those
  # of a review on the pull request.
  defp findings(%Workload{} = w, agent_text) do
    record = w.record || %{}
    review_lens = WorkloadView.lens(w)

    before_the_push =
      for %{} = finding <- List.wrap(record["prepushFindings"]) do
        finding_row(w, "before the push", finding["lens"], finding["round"], finding, agent_text)
        |> Map.put(:outcome, outcome(finding["outcome"]))
      end

    in_review =
      for %{} = finding <- List.wrap(get_in(record, ["review", "findings"])) do
        finding_row(w, "review", review_lens, nil, finding, agent_text)
      end

    before_the_push ++ in_review
  end

  defp finding_row(w, source, lens, round, finding, agent_text) do
    location = Finding.place(finding["location"])

    row =
      Map.merge(keys(w), %{
        source: source,
        lens: lens,
        round: round,
        finding_key: finding_key(lens, finding["title"], location),
        severity: finding["severity"],
        blocking: finding["blocking"],
        path: location && location.path,
        line: location && location.line,
        outcome: nil
      })

    if agent_text,
      do:
        Map.merge(row, %{
          title: text(finding["title"]),
          evidence: text(finding["evidence"]),
          revision: text(finding["revision"])
        }),
      else: row
  end

  # The same finding, said again, is the same key: by its lens, title and place, and not the
  # round it was said in.
  defp finding_key(lens, title, location) do
    place = location && "#{location.path}:#{location.line}"

    :crypto.hash(:sha256, Enum.join([lens, title, place], "|"))
    |> Base.encode16(case: :lower)
    |> binary_part(0, 16)
  end

  defp outcome("OUTCOME_FIXED"), do: "fixed"
  defp outcome("OUTCOME_REJECTED"), do: "rejected"
  defp outcome(_), do: nil

  defp verdicts(%Workload{record: record} = w, agent_text) do
    review =
      case record do
        %{"review" => %{"verdict" => verdict} = review} ->
          findings = for %{} = f <- List.wrap(review["findings"]), do: f

          row =
            Map.merge(keys(w), %{
              kind: "review",
              lens: review["lens"] || WorkloadView.lens(w),
              verdict: verdict,
              commit: review["commit"],
              at: w.finished_at || w.inserted_at,
              findings: length(findings),
              blocking_findings: Enum.count(findings, &(&1["blocking"] == true))
            })

          [if(agent_text, do: Map.put(row, :notes, notes(review["notes"])), else: row)]

        _ ->
          []
      end

    completeness =
      case record do
        %{"completeness" => %{"verdict" => verdict} = judged} ->
          requirements = for %{} = r <- List.wrap(judged["requirements"]), do: r

          row =
            Map.merge(keys(w), %{
              kind: "completeness",
              verdict: verdict,
              commit: judged["commit"],
              at: w.finished_at || w.inserted_at,
              requirements_met: Enum.count(requirements, &(&1["status"] == "met")),
              requirements_total: length(requirements)
            })

          [
            if(agent_text,
              do: Map.put(row, :requirements, requirements(requirements)),
              else: row
            )
          ]

        _ ->
          []
      end

    review ++ completeness
  end

  defp notes(notes), do: notes |> List.wrap() |> Enum.map_join("\n", &text/1)

  defp requirements(requirements),
    do: Enum.map_join(requirements, "\n", &"#{text(&1["text"])} (#{&1["status"]})")

  # The spend ledger's rows, in the order they were made. A row is its own place: the time it
  # happened and its id.
  defp spend_rows(request) do
    query =
      from e in SpendEntry,
        left_join: w in Workload,
        on: w.id == e.workload_id,
        where: e.occurred_at >= ^request.from and e.occurred_at < ^request.to,
        order_by: [e.occurred_at, e.id],
        limit: ^(request.limit + 1),
        select: {e, fragment("?#>>'{ticket,key}'", w.workload)}

    query =
      case request.after do
        nil ->
          query

        {at, id, _} ->
          from [e, _] in query,
            where: fragment("(?, ?) >= (?, ?)", e.occurred_at, e.id, ^at, type(^id, :binary_id))
      end

    taken =
      for {entry, key} <- Repo.all(query) do
        {{entry.occurred_at, entry.id, 0}, spend_row(entry, key)}
      end

    split(taken, request.limit)
  end

  defp spend_row(%SpendEntry{} = e, key) do
    %{
      id: e.id,
      workload_id: e.workload_id,
      repository: e.repository,
      ticket_number: e.ticket_number,
      ticket_key: ticket_key(e.repository, e.ticket_number, key),
      epic_number: e.epic_number,
      pull_request_number: e.pull_request_number,
      branch: e.branch,
      step: e.step,
      kind: e.kind,
      lens: e.lens,
      round: e.round,
      unit: e.unit,
      source: e.source,
      amount: e.amount,
      input: e.input,
      output: e.output,
      cache_creation: e.cache_creation,
      cache_read: e.cache_read,
      runtime: e.runtime,
      model: e.model,
      occurred_at: e.occurred_at
    }
  end

  defp blank(""), do: nil
  defp blank(value), do: value

  # Agent text as the reads of it give it: cleaned of terminal escapes, and nothing when empty.
  defp text(value) when is_binary(value) do
    case value |> Account.clean() |> String.trim() do
      "" -> nil
      cleaned -> cleaned
    end
  end

  defp text(_), do: nil

  @doc "A page as CSV: one header row, then a row for each, ended by a CRLF as the format has it."
  @spec csv(map()) :: iodata()
  def csv(%{columns: columns, rows: rows}) do
    [line(Enum.map(columns, &Atom.to_string/1))] ++
      for row <- rows, do: line(Enum.map(columns, &cell(Map.get(row, &1))))
  end

  defp line(cells), do: [Enum.intersperse(Enum.map(cells, &quote_cell/1), ","), "\r\n"]

  defp cell(nil), do: ""
  defp cell(list) when is_list(list), do: Enum.map_join(list, ";", &cell/1)
  defp cell(%DateTime{} = at), do: DateTime.to_iso8601(at)
  defp cell(value) when is_binary(value), do: value
  defp cell(value), do: to_string(value)

  # A cell that a spreadsheet would read as a formula is written with a leading apostrophe, so
  # that text an agent wrote cannot run when a person opens the file.
  defp quote_cell(<<first, _::binary>> = text) when first in [?=, ?+, ?-, ?@, ?\t, ?\r] do
    if text =~ ~r/\A-?[0-9]+(\.[0-9]+)?\z/, do: text, else: quote_cell("'" <> text)
  end

  defp quote_cell(text) do
    if String.contains?(text, [",", "\"", "\n", "\r"]),
      do: ["\"", String.replace(text, "\"", "\"\""), "\""],
      else: text
  end
end
