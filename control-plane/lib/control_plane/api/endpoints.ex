defmodule ControlPlane.Api.Endpoints do
  @moduledoc """
  The read-only endpoints. Each takes the connection, the path's parameters, and the signed-in
  login, and answers JSON. A parameter that is not what it should be is a 400 or a 404, never
  an error that reaches the person.
  """

  import Plug.Conn

  alias ControlPlane.Api.Read
  alias ControlPlane.{Spend, Workloads}

  @default_page 100
  @keepalive_ms 15_000

  def session(conn, _params, _settings, login), do: json(conn, 200, %{login: login})

  def tickets(conn, _params, _settings, _login) do
    with {:ok, limit} <- int(conn, "limit", 50, 1..200),
         {:ok, offset} <- int(conn, "offset", 0, 0..1_000_000) do
      json(conn, 200, %{tickets: Read.tickets(limit, offset)})
    else
      :error -> bad(conn, "limit and offset must be whole numbers in range")
    end
  end

  def schedule(conn, _params, _settings, _login), do: json(conn, 200, Read.schedule())

  def queue(conn, _params, _settings, _login),
    do: json(conn, 200, %{waiting: ControlPlane.Queue.list()})

  # The body is read by the parser every write goes through, so a body that is not a move is
  # one the queue refuses.
  def move(conn, %{"id" => id}, _settings, login) do
    with {:ok, id} <- Ecto.UUID.cast(id),
         {:ok, move, conn} <- sent(conn) do
      case ControlPlane.Queue.move(id, move, login) do
        :ok -> json(conn, 200, %{moved: true})
        {:error, :unknown} -> not_found(conn)
        {:error, :not_waiting} -> json(conn, 409, %{error: "the workload is not waiting"})
        {:error, :bad_move} -> bad(conn, "that is not a move")
      end
    else
      :error -> not_found(conn)
      {:error, conn} -> bad(conn, "a move is a small JSON object")
    end
  end

  # A move is a few bytes.
  defp sent(conn) do
    with {:ok, body, conn} <- Plug.Conn.read_body(conn, length: 1_000),
         {:ok, %{} = move} <- Jason.decode(body) do
      {:ok, move, conn}
    else
      _ -> {:error, conn}
    end
  end

  # `GET /api/soak?hours=24&slots=2`: what the last `hours` hours of running showed, for a test
  # of `slots` slots.
  def soak(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    with {:ok, hours} <- int(conn, "hours", 24, 1..720),
         {:ok, slots} <- int(conn, "slots", 1, 1..64) do
      to = DateTime.utc_now()
      from = DateTime.add(to, -hours * 3600, :second)
      json(conn, 200, ControlPlane.Soak.report(from, to, slots))
    else
      _ -> bad(conn, "hours is a whole number from 1 to 720 and slots one from 1 to 64")
    end
  end

  # `GET /api/refusals?days=7`: what the guardrails turned away on each of the last `days` days.
  def refusals(conn, _params, _settings, _login) do
    with {:ok, days} <- int(conn, "days", 7, 1..90) do
      json(conn, 200, ControlPlane.Refusals.per_day(DateTime.utc_now(), days))
    else
      _ -> bad(conn, "days is a whole number from 1 to 90")
    end
  end

  # `GET /api/slo?days=28`: the indicators over the last `days` days, ending now.
  def slo(conn, _params, _settings, _login) do
    with {:ok, days} <- int(conn, "days", ControlPlane.Slo.objectives().window_days, 1..90) do
      to = DateTime.utc_now()
      json(conn, 200, ControlPlane.Slo.report(DateTime.add(to, -days * 86_400, :second), to))
    else
      _ -> bad(conn, "days is a whole number from 1 to 90")
    end
  end

  # `GET /api/alerts`: the alerts that are true now, each with its runbook's path in the repository.
  def alerts(conn, _params, _settings, _login),
    do: json(conn, 200, %{alerts: ControlPlane.Alerts.evaluate()})

  # `GET /api/health`: 200 while the database answers, 503 and the reason while it does not, for a
  # probe from outside the platform. It needs no login and tells nothing else.
  def health(conn, _params, _settings, _login) do
    case ControlPlane.Health.check() do
      :ok -> json(conn, 200, %{status: "ok"})
      {:error, reason} -> json(conn, 503, %{status: "unavailable", reason: reason})
    end
  end

  # `GET /api/fleet?slots=4`: what that many slots would do, predicted from the records and checked
  # against what happened. Without `slots` it is the slots connected now, and at least one.
  def fleet(conn, _params, _settings, _login) do
    with {:ok, slots} <- int(conn, "slots", max(ControlPlane.Scheduling.slots(), 1), 1..64) do
      json(
        conn,
        200,
        ControlPlane.FleetModel.report(
          DateTime.utc_now(),
          slots,
          ControlPlane.Scheduling.multiplier(),
          ControlPlane.Slo.objectives().spend_usd
        )
      )
    else
      _ -> bad(conn, "slots is a whole number from 1 to 64")
    end
  end

  def findings(conn, params, _settings, _login) do
    case ticket_params(params) do
      {:ok, repository, number} ->
        json(conn, 200, %{findings: ControlPlane.Findings.of_ticket(repository, number)})

      _ ->
        not_found(conn)
    end
  end

  # `GET /api/tickets/:o/:n/trace`: the ticket's whole life as one tree of spans, built from what
  # is stored, with what a diagnosis by rule says of it and what is not in it.
  def trace(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params),
         %{} = trace <- ControlPlane.TicketTrace.build(repository, number) do
      json(conn, 200, Map.put(trace, :diagnosis, ControlPlane.TraceDiagnosis.of(trace)))
    else
      _ -> not_found(conn)
    end
  end

  # `GET /api/tickets/:o/:n/attempts/diff?a=<run>&b=<run>`: what two runs of the ticket recorded
  # differently, and what they recorded the same.
  def attempts_diff(conn, params, _settings, _login) do
    conn = fetch_query_params(conn)

    with {:ok, repository, number} <- ticket_params(params),
         a when is_binary(a) <- conn.query_params["a"],
         b when is_binary(b) <- conn.query_params["b"] do
      case ControlPlane.AttemptDiff.between(repository, number, a, b) do
        {:ok, diff} -> json(conn, 200, diff)
        :not_found -> not_found(conn)
      end
    else
      :error -> not_found(conn)
      _ -> bad(conn, "a and b are the ids of two runs of the ticket")
    end
  end

  def precision(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    case conn.query_params["repository"] do
      repository when is_binary(repository) and repository != "" ->
        json(conn, 200, %{lenses: ControlPlane.Findings.precision(repository)})

      _ ->
        bad(conn, "repository is needed")
    end
  end

  # A mark is a few bytes: which workload, which finding, and whether it is wrong.
  def mark_finding(conn, _params, _settings, login) do
    with {:ok, %{"workload" => id, "key" => key, "wrong" => wrong}, conn}
         when is_boolean(wrong) and is_binary(key) <-
           sent(conn),
         {:ok, id} <- Ecto.UUID.cast(id) do
      case ControlPlane.Findings.mark(id, key, wrong, login) do
        :ok -> json(conn, 200, %{marked: wrong})
        {:error, :unknown} -> not_found(conn)
      end
    else
      _ -> bad(conn, "a mark names a workload and a finding, and says whether it is wrong")
    end
  end

  # `GET /api/labels/queue?repository=`: the next thing a judge said that nobody has labelled,
  # and how many are labelled and how many are left.
  def label_queue(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)
    json(conn, 200, ControlPlane.Labelling.next(optional_repository(conn)))
  end

  # `GET /api/calibration?repository=`: how far each judge agrees with a person's labels.
  def calibration(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)
    json(conn, 200, ControlPlane.Calibration.report(optional_repository(conn)))
  end

  defp optional_repository(conn) do
    case conn.query_params["repository"] do
      repository when is_binary(repository) and repository != "" -> repository
      _ -> nil
    end
  end

  # A label is a few bytes: what kind of thing, which one, and the person's call on it.
  def label(conn, _params, _settings, login) do
    with {:ok, %{"kind" => kind, "id" => id, "call" => call}, conn}
         when is_binary(kind) and is_binary(id) and is_binary(call) <- sent(conn) do
      case ControlPlane.Labelling.label(kind, id, call, login) do
        :ok -> json(conn, 200, %{labelled: true})
        {:error, :unknown} -> not_found(conn)
        {:error, :bad_call} -> bad(conn, "a call is pass or fail")
      end
    else
      _ -> bad(conn, "a label names a kind and a thing, and says pass or fail")
    end
  end

  def ticket(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params),
         %{} = ticket <- Read.ticket(repository, number) do
      json(conn, 200, ticket)
    else
      _ -> not_found(conn)
    end
  end

  def workload(conn, %{"id" => id}, _settings, _login) do
    case find(id) do
      nil -> not_found(conn)
      workload -> json(conn, 200, Read.workload(workload))
    end
  end

  def events(conn, %{"id" => id}, _settings, _login) do
    with %{} <- find(id),
         {:ok, after_sequence} <- int(conn, "after", 0, 0..1_000_000_000),
         {:ok, limit} <- int(conn, "limit", @default_page, 1..Read.max_page()) do
      json(conn, 200, Read.events(id, after_sequence, limit))
    else
      nil -> not_found(conn)
      :error -> bad(conn, "after and limit must be whole numbers in range")
    end
  end

  def steps(conn, %{"id" => id}, _settings, _login) do
    case find(id) do
      nil -> not_found(conn)
      workload -> json(conn, 200, %{steps: Read.steps(workload)})
    end
  end

  def gates(conn, %{"id" => id}, _settings, _login) do
    case find(id) do
      nil -> not_found(conn)
      workload -> json(conn, 200, %{gates: Read.gates(workload)})
    end
  end

  def verdicts(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params) do
      json(conn, 200, %{verdicts: Read.verdicts(repository, number)})
    else
      _ -> not_found(conn)
    end
  end

  def review_effort(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params) do
      json(conn, 200, Read.review_effort(repository, number))
    else
      _ -> not_found(conn)
    end
  end

  def account(conn, %{"id" => id}, _settings, _login) do
    case find(id) do
      nil -> not_found(conn)
      workload -> json(conn, 200, Read.agent_text(workload))
    end
  end

  def spend_ticket(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params) do
      json(conn, 200, Spend.ticket(repository, number))
    else
      _ -> not_found(conn)
    end
  end

  def spend_epic(conn, params, _settings, _login) do
    with {:ok, repository, number} <- ticket_params(params) do
      json(conn, 200, Spend.epic(repository, number))
    else
      _ -> not_found(conn)
    end
  end

  def spend_branch(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    case {conn.query_params["repository"], conn.query_params["branch"]} do
      {repository, branch} when is_binary(repository) and is_binary(branch) and branch != "" ->
        json(conn, 200, Spend.branch(repository, branch))

      _ ->
        bad(conn, "repository and branch are needed")
    end
  end

  def spend_days(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    with repository when is_binary(repository) and repository != "" <-
           conn.query_params["repository"],
         {:ok, days} <- int(conn, "days", 7, 1..366) do
      json(conn, 200, %{days: Spend.by_day(repository, days)})
    else
      _ -> bad(conn, "repository is needed, and days must be a whole number from 1 to 366")
    end
  end

  # `GET /api/spend/merged?days=14`: what each ticket whose pull request merged in the window
  # cost, from the ledger, with the median and mean of those known.
  def spend_merged(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    case int(conn, "days", 14, 1..366) do
      {:ok, days} -> json(conn, 200, Spend.merged_tickets(days))
      _ -> bad(conn, "days must be a whole number from 1 to 366")
    end
  end

  def spend_overview(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    case int(conn, "days", 28, 1..366) do
      {:ok, days} -> json(conn, 200, Spend.overview(days))
      _ -> bad(conn, "days must be a whole number from 1 to 366")
    end
  end

  # `GET /api/outcomes?group=skill&days=28&change_size=small`: how work fared, grouped by skill,
  # lens, release or model, with each group's sample size and what is not known.
  def outcomes(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    with {:ok, group} <- one_of(conn.query_params["group"], ControlPlane.Outcomes.groups()),
         {:ok, days} <- int(conn, "days", 28, 1..ControlPlane.Outcomes.max_days()),
         filters = [
           change_size: conn.query_params["change_size"],
           ticket_size: conn.query_params["ticket_size"]
         ],
         %{} = report <- ControlPlane.Outcomes.report(group, days, filters) do
      json(conn, 200, report)
    else
      _ ->
        bad(
          conn,
          "group is one of #{Enum.join(ControlPlane.Outcomes.groups(), ", ")}; days is a whole number from 1 to #{ControlPlane.Outcomes.max_days()}; change_size and ticket_size are bands the report names"
        )
    end
  end

  defp one_of(value, allowed), do: if(value in allowed, do: {:ok, value}, else: :error)

  # `GET /api/export?table=runs&format=csv&days=1`: one table of the record, joinable with the
  # others, as CSV or JSON. What the agent wrote is in it only when `include=agent_text` asks,
  # and a page that stopped at the row cap says where to go on, in the body and in a header.
  def export(conn, _params, _settings, _login) do
    conn = fetch_query_params(conn)

    case ControlPlane.Export.request(conn.query_params) do
      {:ok, request} ->
        page = ControlPlane.Export.page(request)
        conn = if page.next, do: put_resp_header(conn, "x-next-cursor", page.next), else: conn
        exported(conn, request, page)

      {:error, message} ->
        bad(conn, message)
    end
  end

  defp exported(conn, %{format: :json}, page),
    do: json(conn, 200, %{page | columns: Enum.map(page.columns, &Atom.to_string/1)})

  defp exported(conn, request, page) do
    name = "heph-#{page.table}-#{Date.to_iso8601(DateTime.to_date(request.from))}.csv"

    conn
    |> put_resp_content_type("text/csv")
    |> put_resp_header("content-disposition", ~s(attachment; filename="#{name}"))
    |> send_resp(200, ControlPlane.Export.csv(page))
  end

  def questions(conn, _params, _settings, _login),
    do: json(conn, 200, %{questions: Read.questions()})

  @doc """
  A stream of a workload's events as server-sent events: those after the cursor (the `after`
  parameter, or the `Last-Event-ID` a reconnecting browser sends) and then each event as it is
  appended, in order, until the one that finishes the workload. The database is the only
  source: the stream looks for new events at a short interval, so nothing has to be told that
  an event was kept. It ends when the session stops being good.
  """
  def stream(%Plug.Conn{method: "HEAD"} = conn, _params, _settings, _login),
    do: send_resp(conn, 200, "")

  def stream(conn, %{"id" => id}, settings, _login) do
    with %{} <- find(id),
         {:ok, cursor} <- cursor(conn) do
      conn =
        conn
        |> put_resp_content_type("text/event-stream")
        |> put_resp_header("cache-control", "no-cache")
        |> put_resp_header("x-accel-buffering", "no")
        |> send_chunked(200)

      follow(conn, id, cursor, settings, System.monotonic_time(:millisecond))
    else
      nil -> not_found(conn)
      :error -> bad(conn, "after must be a whole number")
    end
  end

  defp cursor(conn) do
    conn = fetch_query_params(conn)

    case conn.query_params["after"] || List.first(get_req_header(conn, "last-event-id")) do
      nil -> {:ok, 0}
      value -> parse_int(value, 0..1_000_000_000)
    end
  end

  defp follow(conn, id, cursor, settings, last_sent) do
    case Read.events_after(id, cursor, Read.max_page()) do
      [] ->
        Process.sleep(settings.poll_ms)
        idle(conn, id, cursor, settings, last_sent)

      events ->
        send_events(conn, events, id, settings)
    end
  end

  # Nothing new: stop if the session is no longer good, say the connection is alive now and
  # then so a proxy does not close it, and look again.
  defp idle(conn, id, cursor, settings, last_sent) do
    now = System.monotonic_time(:millisecond)

    with {:ok, _login} <- ControlPlane.Api.Session.login(conn, settings),
         {:ok, conn, last_sent} <- keepalive(conn, now, last_sent) do
      follow(conn, id, cursor, settings, last_sent)
    else
      _ -> conn
    end
  end

  defp keepalive(conn, now, last_sent) when now - last_sent >= @keepalive_ms do
    case chunk(conn, ": keepalive\n\n") do
      {:ok, conn} -> {:ok, conn, now}
      {:error, _} -> :closed
    end
  end

  defp keepalive(conn, _now, last_sent), do: {:ok, conn, last_sent}

  defp send_events(conn, [event | rest], id, settings) do
    case chunk(conn, frame(event)) do
      {:ok, conn} when event.kind == "finished" ->
        conn

      {:ok, conn} when rest == [] ->
        follow(conn, id, event.sequence, settings, System.monotonic_time(:millisecond))

      {:ok, conn} ->
        send_events(conn, rest, id, settings)

      {:error, _closed} ->
        conn
    end
  end

  defp frame(event) do
    data = Jason.encode!(Read.event(event))
    "id: #{event.sequence}\nevent: #{event.kind}\ndata: #{data}\n\n"
  end

  defp find(id) do
    case Ecto.UUID.cast(id) do
      {:ok, id} -> Workloads.get(id)
      :error -> nil
    end
  end

  defp ticket_params(%{"owner" => owner, "name" => name, "number" => number}) do
    case parse_int(number, 1..1_000_000_000) do
      {:ok, number} -> {:ok, "#{owner}/#{name}", number}
      :error -> :error
    end
  end

  defp int(conn, name, default, range) do
    conn = fetch_query_params(conn)

    case conn.query_params[name] do
      nil -> {:ok, default}
      value -> parse_int(value, range)
    end
  end

  defp parse_int(value, range) when is_binary(value) do
    case Integer.parse(value) do
      {number, ""} -> if number in range, do: {:ok, number}, else: :error
      _ -> :error
    end
  end

  defp parse_int(_, _), do: :error

  defp json(conn, status, body) do
    conn |> put_resp_content_type("application/json") |> send_resp(status, Jason.encode!(body))
  end

  defp bad(conn, message), do: json(conn, 400, %{error: message})
  defp not_found(conn), do: json(conn, 404, %{error: "not found"})
end
