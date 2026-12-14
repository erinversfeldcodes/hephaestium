import Config

# Where the connection comes from when it is not the default of the environment.
if url = System.get_env("DATABASE_URL") do
  config :control_plane, ControlPlane.Repo, url: url
end

# A release has no development default to fall back on, so it does not start without a database.
if config_env() == :prod and System.get_env("DATABASE_URL", "") == "" do
  raise "DATABASE_URL is not set: a release cannot start without a database"
end

# A setting that is a whole number in a range, or nothing when the variable is not set.
whole_number = fn name, range ->
  case System.get_env(name) do
    value when value in [nil, ""] ->
      nil

    value ->
      case Integer.parse(value) do
        {number, ""} ->
          if number in range,
            do: number,
            else: raise("#{name} must be a whole number from #{range.first} to #{range.last}")

        _ ->
          raise "#{name} must be a whole number from #{range.first} to #{range.last}, not #{inspect(value)}"
      end
  end
end

# How much is logged. A release logs at info: at debug Ecto writes every query, with its
# parameters (ticket text among them), to the platform's logs (#292). Raised to debug the queries
# are logged again, so it can be done to find a fault without a rebuild. Development and tests
# keep the level their own configuration gives unless this is set.
log_level =
  case System.get_env("HEPH_LOG_LEVEL") do
    value when value in [nil, ""] ->
      if config_env() == :prod, do: :info, else: nil

    value when value in ["debug", "info", "warning", "error"] ->
      String.to_atom(value)

    value ->
      raise "HEPH_LOG_LEVEL must be debug, info, warning or error, not #{inspect(value)}"
  end

if log_level, do: config(:logger, level: log_level)

# A query is logged at debug, which a release's level does not reach.
if config_env() == :prod, do: config(:control_plane, ControlPlane.Repo, log: :debug)

# Over TLS, checking the server's certificate against the system's roots and its name against the
# host connected to. A hosted database requires it, and a connection that does not check would
# accept anyone's certificate.
if System.get_env("HEPH_DB_SSL") == "true" do
  config :control_plane, ControlPlane.Repo,
    ssl: [
      verify: :verify_peer,
      cacerts: :public_key.cacerts_get(),
      customize_hostname_check: [match_fun: :public_key.pkix_verify_hostname_match_fun(:https)]
    ]
end

if pool_size = whole_number.("HEPH_DB_POOL_SIZE", 1..1000) do
  config :control_plane, ControlPlane.Repo, pool_size: pool_size
end

# The listener the platform's health check calls. Off unless a port is named.
if port = whole_number.("HEPH_HEALTH_PORT", 1..65535) do
  config :control_plane, :health, port: port
end

# The HTTP API behind a GitHub login. Off unless a port is named. A secret is read from its
# variable, or from the file a `_FILE` variable names (a platform's mounted secret); it is never
# printed, and a message about it names the variable only.
secret = fn name ->
  case {System.get_env(name, ""), System.get_env(name <> "_FILE", "")} do
    {"", ""} -> nil
    {value, ""} -> String.trim(value)
    {_, path} -> path |> File.read!() |> String.trim()
  end
end

if port = whole_number.("HEPH_API_PORT", 1..65535) do
  secret_key_base = secret.("HEPH_API_SECRET_KEY_BASE")

  if secret_key_base in [nil, ""] do
    raise "HEPH_API_SECRET_KEY_BASE is not set: the API will not start without a key to sign sessions with"
  end

  config :control_plane, :api,
    port: port,
    secret_key_base: secret_key_base,
    client_id: secret.("HEPH_API_GITHUB_CLIENT_ID"),
    client_secret: secret.("HEPH_API_GITHUB_CLIENT_SECRET"),
    base_url: System.get_env("HEPH_API_BASE_URL", ""),
    static_dir: System.get_env("HEPH_API_STATIC_DIR", ""),
    allowed_logins:
      "HEPH_API_ALLOWED_LOGINS"
      |> System.get_env("")
      |> String.split(",", trim: true)
      |> Enum.map(&String.trim/1)
end

# Where a person reads what an agent wrote, signed in. Both repositories are public, so when this is
# set the ticket and the pull request carry a link to the run here instead of the agent's words;
# when it is not, they carry the words as they always did. It is a setting of its own, not the
# API's base URL, because a laptop sets that for the login and has nowhere public to point.
case System.get_env("HEPH_DASHBOARD_URL", "") do
  "" ->
    :ok

  value ->
    uri = URI.parse(String.trim(value))

    if uri.scheme not in ["http", "https"] or uri.host in [nil, ""] do
      raise "HEPH_DASHBOARD_URL must be an http or https address, such as https://heph.example"
    end

    config :control_plane, :dashboard, url: String.trim(value)
end

# Executors on developers' machines run the workloads, over the API, instead of this process
# starting one. Off unless `workers` is named. It needs the API, which is where executors
# connect, so it is refused without one.
case System.get_env("HEPH_EXECUTOR_LINK") do
  value when value in [nil, "", "local"] ->
    :ok

  "workers" ->
    if System.get_env("HEPH_API_PORT", "") == "" do
      raise "HEPH_EXECUTOR_LINK=workers needs HEPH_API_PORT: executors connect through the API"
    end

    link = [enabled: true]

    link =
      case whole_number.("HEPH_LEASE_SECONDS", 10..3600) do
        nil -> link
        seconds -> Keyword.put(link, :lease_seconds, seconds)
      end

    link =
      case whole_number.("HEPH_CLAIM_WAIT_SECONDS", 1..55) do
        nil -> link
        seconds -> Keyword.put(link, :claim_wait_ms, seconds * 1000)
      end

    config :control_plane, :executor_link, link

  value ->
    raise "HEPH_EXECUTOR_LINK must be local or workers, not #{inspect(value)}"
end

# A code host's webhooks, on the API's listener. Off unless the secret is named, as a file that
# holds it (a laptop's, or a platform that mounts secrets) or as a variable (Fly keeps secrets
# as variables). Either is read when a delivery arrives, so the secret is never in this
# process's configuration, only where to read it from. It needs the API, which is where the
# route is.
webhook_file = System.get_env("HEPH_WEBHOOK_SECRET_FILE", "")
webhook_variable = System.get_env("HEPH_WEBHOOK_SECRET", "")

if webhook_file != "" or webhook_variable != "" do
  if System.get_env("HEPH_API_PORT", "") == "" do
    raise "HEPH_WEBHOOK_SECRET_FILE or HEPH_WEBHOOK_SECRET needs HEPH_API_PORT: webhooks arrive through the API"
  end

  if webhook_file != "" and webhook_variable != "" do
    raise "HEPH_WEBHOOK_SECRET and HEPH_WEBHOOK_SECRET_FILE are both set: name the secret one way"
  end

  if webhook_file != "" do
    config :control_plane, :webhooks, secret_file: Path.expand(webhook_file)
  else
    config :control_plane, :webhooks, secret_variable: "HEPH_WEBHOOK_SECRET"
  end
end

# How Oban's nodes tell each other that work arrived. By default the database does, with
# LISTEN/NOTIFY, which a pooled connection in transaction mode cannot carry; `pg` uses Erlang's
# process groups instead and sends nothing through the database.
case System.get_env("HEPH_OBAN_NOTIFIER") do
  value when value in [nil, "", "postgres"] -> :ok
  "pg" -> config :control_plane, Oban, notifier: Oban.Notifiers.PG
  value -> raise "HEPH_OBAN_NOTIFIER must be pg or postgres, not #{inspect(value)}"
end

# A deployment nobody uses all the time (a preview) turns the recurring work off, so that its
# database can suspend. Without the cron plugin nothing is scheduled; without the stager no
# query asks every second for jobs that became due; without a peer no query renews leadership.
# Jobs still run when something inserts one, because the node that inserts it is told directly.
case System.get_env("HEPH_RECURRING_JOBS") do
  value when value in [nil, "", "on"] ->
    :ok

  "off" ->
    config :control_plane, Oban, plugins: [], stage_interval: :infinity, peer: false
    # The sweep for lapsed leases asks the database every few seconds, which keeps it awake too.
    config :control_plane, :executor_link, reap: false

  value ->
    raise "HEPH_RECURRING_JOBS must be on or off, not #{inspect(value)}"
end

# Connect through Postgres's Unix socket in this directory instead of TCP (#140). Another
# project's script on the same machine stops every BEAM that holds a TCP connection to port
# 5432, whichever project it belongs to; a socket connection is not one.
case System.get_env("HEPH_PG_SOCKET_DIR") do
  dir when dir in [nil, ""] -> :ok
  dir -> config :control_plane, ControlPlane.Repo, socket_dir: dir
end

# How long a run that did not complete keeps its checkout, in whole hours.
keep_hours =
  case System.get_env("HEPH_WORKSPACE_KEEP_HOURS") do
    value when value in [nil, ""] ->
      nil

    value ->
      case Integer.parse(value) do
        {hours, ""} when hours >= 0 ->
          hours

        _ ->
          raise "HEPH_WORKSPACE_KEEP_HOURS must be a whole number of hours, not #{inspect(value)}"
      end
  end

# How long a ticket may wait with nothing happening before it is stalled, in minutes.
case whole_number.("HEPH_STALLED_MINUTES", 1..10080) do
  nil -> :ok
  minutes -> config :control_plane, :stalled, after_minutes: minutes
end

# The free space, in megabytes, below which a run is not started. 0 turns the check off.
min_free_mb =
  case System.get_env("HEPH_MIN_FREE_MB") do
    value when value in [nil, ""] ->
      nil

    value ->
      case Integer.parse(value) do
        {megabytes, ""} when megabytes >= 0 ->
          megabytes

        _ ->
          raise "HEPH_MIN_FREE_MB must be a whole number of megabytes, not #{inspect(value)}"
      end
  end

runner =
  [
    executor: System.get_env("HEPH_EXECUTOR"),
    runs_dir: System.get_env("HEPH_RUNS_DIR"),
    workspace_keep_hours: keep_hours,
    min_free_mb: min_free_mb
  ]
  |> Enum.reject(fn {_key, value} -> value in [nil, ""] end)

if runner != [] do
  config :control_plane, :runner, runner
end

# How long a workload may run, in seconds. Not set, intake's own default stands. Four hours, four
# times that default, is the most: past it a stuck run would hold a worker for most of a day.
workload_timeout =
  case System.get_env("HEPH_WORKLOAD_TIMEOUT") do
    value when value in [nil, ""] ->
      nil

    value ->
      case Integer.parse(value) do
        {seconds, ""} when seconds in 60..14_400 ->
          seconds

        _ ->
          raise "HEPH_WORKLOAD_TIMEOUT must be a whole number of seconds from 60 to 14400"
      end
  end

intake =
  [
    repositories:
      "HEPH_REPOSITORIES"
      |> System.get_env("")
      |> String.split(",", trim: true)
      |> Enum.map(&String.trim/1),
    heph: System.get_env("HEPH_BIN"),
    gh: System.get_env("HEPH_GH"),
    timeout_seconds: workload_timeout
  ]
  |> Enum.reject(fn {_key, value} -> value in [nil, "", []] end)

if intake != [] do
  config :control_plane, :intake, intake
end

# Settling a ticket: how many times a cancelled check is re-run, how many
# revisions a failing pull request gets, and the repositories whose green pull
# requests are merged (none of any unless set).
integer = fn name ->
  case whole_number.(name, 0..1_000_000) do
    nil -> []
    count -> [{name, count}]
  end
end

# An App on GitHub: its id and its private key, which is in a file (the laptop's way) or in a
# variable (a platform's secret store), named `<PREFIX>_ID`, `<PREFIX>_KEY` and `<PREFIX>_KEY_FILE`.
# With the id or the key missing nothing is done as the App. A key file is never read here, only
# where it is.
github_app = fn prefix ->
  for {suffix, key} <- [{"_ID", :app_id}, {"_KEY", :key}, {"_KEY_FILE", :key_file}],
      name = prefix <> suffix,
      value = System.get_env(name, "") |> String.trim(),
      value != "",
      do:
        {key,
         case key do
           :key_file -> Path.expand(value)
           # The key's own lines are what is signed with; only the ends of the value are trimmed.
           :key -> String.trim_trailing(System.get_env(name)) <> "\n"
           _ -> value
         end}
end

# The review App approves a pull request.
review_app = github_app.("HEPH_REVIEW_APP")
if review_app != [], do: config(:control_plane, :review_app, review_app)

# How many slots a soak has shown safe, which a worker's declared slots are held to. With none
# set, a worker is counted at one. Raise it only after a passing soak report (`/api/soak`).
case System.get_env("HEPH_PROVEN_SLOTS", "") |> String.trim() do
  # Until a soak has passed at more, a worker is counted at one slot. The tests set their own.
  "" ->
    if config_env() != :test, do: config(:control_plane, :parallelism, proven: 1)

  text ->
    case Integer.parse(text) do
      {proven, ""} when proven >= 1 and proven <= 64 ->
        config :control_plane, :parallelism, proven: proven

      _ ->
        raise "HEPH_PROVEN_SLOTS must be a whole number from 1 to 64, not #{inspect(text)}"
    end
end

# How many tickets may be open at once, as a multiple of the connected slots.
case System.get_env("HEPH_OPEN_LIMIT_MULTIPLIER", "") |> String.trim() do
  "" ->
    :ok

  text ->
    case Float.parse(text) do
      {multiplier, ""} when multiplier > 0 ->
        config :control_plane, :schedule, multiplier: multiplier

      _ ->
        raise "HEPH_OPEN_LIMIT_MULTIPLIER must be a number above zero, not #{inspect(text)}"
    end
end

# The App the control plane acts as on GitHub, with a token of its installation on the repository
# each call concerns, in place of a personal token. With none set, `gh` acts with the credential
# it holds.
control_app = github_app.("HEPH_APP")
if control_app != [], do: config(:control_plane, :control_app, control_app)

settle =
  for({"HEPH_RERUNS", count} <- integer.("HEPH_RERUNS"), do: {:reruns, count}) ++
    for({"HEPH_REVISIONS", count} <- integer.("HEPH_REVISIONS"), do: {:revisions, count}) ++
    case System.get_env("HEPH_AUTOMERGE", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [automerge: repositories]
    end ++
    case System.get_env("HEPH_INTEGRATION", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [integration: repositories]
    end

# What a run's agent may reach beyond its workspace, each off until a person lists the repository:
# subagents, a search of the web, and the hosts a page may be fetched from.
list = fn name ->
  System.get_env(name, "")
  |> String.split(",")
  |> Enum.map(&String.trim/1)
  |> Enum.reject(&(&1 == ""))
end

# The hosts a page may be fetched from are names, not addresses: no scheme, path or space.
fetch_domains = list.("HEPH_FETCH_DOMAINS")

for host <- fetch_domains,
    not Regex.match?(~r/\A[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?\z/, host) do
  raise "HEPH_FETCH_DOMAINS must be host names, comma-separated, with no scheme or path, not #{inspect(host)}"
end

# Read-only observations of live systems: `owner/name=statements+logs, other/repo=page`.
observe =
  for entry <- list.("HEPH_OBSERVE"),
      [repository, names] <- [String.split(entry, "=", parts: 2)],
      names = names |> String.split("+") |> Enum.map(&String.trim/1) |> Enum.reject(&(&1 == "")),
      names != [],
      into: %{},
      do: {String.trim(repository), names}

reach = [
  subagents: list.("HEPH_SUBAGENTS"),
  search: list.("HEPH_SEARCH"),
  fetch_domains: fetch_domains,
  observe: observe
]

if Enum.any?(reach, fn {_, value} -> value not in [[], %{}] end),
  do: config(:control_plane, :reach, reach)

# Where a burnt budget of the service levels is told: one repository, as owner/name. With none
# named nothing is raised. The objectives are read as `key=value,key=value` and checked when the
# control plane starts, since the keys and ranges are the service levels' own.
slo_repository = System.get_env("HEPH_SLO_NOTICE_REPOSITORY", "") |> String.trim()
slo_objectives = System.get_env("HEPH_SLO_OBJECTIVES", "") |> String.trim()

if slo_repository != "" and not ControlPlane.Repository.valid?(slo_repository),
  do:
    raise(
      "HEPH_SLO_NOTICE_REPOSITORY must be one repository as owner/name, not #{inspect(slo_repository)}"
    )

slo =
  Enum.reject(
    [
      notice_repository: if(slo_repository != "", do: slo_repository),
      objectives: if(slo_objectives != "", do: slo_objectives)
    ],
    fn {_, value} -> is_nil(value) end
  )

if slo != [], do: config(:control_plane, :slo, slo)

# Where the spans of each run are sent, as OTLP over HTTP. With none set nothing is made or sent.
otel_endpoint =
  System.get_env("HEPH_OTEL_ENDPOINT", "") |> String.trim() |> String.trim_trailing("/")

if otel_endpoint != "" do
  case URI.parse(otel_endpoint) do
    %URI{scheme: scheme, host: host}
    when scheme in ["http", "https"] and is_binary(host) and host != "" ->
      config :control_plane, :otel, endpoint: otel_endpoint

    _ ->
      raise "HEPH_OTEL_ENDPOINT must be an http:// or https:// address, not #{inspect(otel_endpoint)}"
  end
end

# How many rounds a run reads its own change under the lenses it needs before it pushes. Zero
# reads nothing; not set, it is two.
prepush_rounds =
  case System.get_env("HEPH_PREPUSH_ROUNDS") do
    value when value in [nil, ""] ->
      []

    value ->
      case Integer.parse(value) do
        {rounds, ""} when rounds >= 0 ->
          [prepush_rounds: rounds]

        _ ->
          raise "HEPH_PREPUSH_ROUNDS must be a whole number of rounds, not #{inspect(value)}"
      end
  end

# A failed run is diagnosed unless HEPH_DIAGNOSE says "off". A cause that stops several
# tickets is proposed as a ticket in HEPH_HARNESS_REPOSITORY, else in the repository of the
# run that made it the third.
if System.get_env("HEPH_DIAGNOSE") == "off", do: config(:control_plane, :diagnose, false)

case System.get_env("HEPH_HARNESS_REPOSITORY", "") do
  "" -> :ok
  repository -> config(:control_plane, :harness_repository, String.trim(repository))
end

# A year of hours and a hundred rechecks are far past anything meant, so a larger number is a
# slip (a unit, an extra digit) and is refused like a value that is not a number.
settle =
  settle ++
    prepush_rounds ++
    case System.get_env("HEPH_REVIEWS", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [reviews: repositories]
    end ++
    case System.get_env("HEPH_COMPLETENESS", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [completeness: repositories]
    end ++
    case System.get_env("HEPH_SKILL_JUDGEMENT", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [skill_judgement: repositories]
    end ++
    case System.get_env("HEPH_ACTION_JUDGEMENT", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [action_judgement: repositories]
    end ++
    case System.get_env("HEPH_CALIBRATION_GATE", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [calibration_gate: repositories]
    end ++
    case System.get_env("HEPH_CALIBRATION_MIN_AGREEMENT", "") |> String.trim() do
      "" ->
        []

      text ->
        case Float.parse(text) do
          {share, ""} when share > 0 and share <= 1 ->
            [calibration_min_agreement: share]

          _ ->
            raise "HEPH_CALIBRATION_MIN_AGREEMENT must be a share above 0 and at most 1, not #{inspect(text)}"
        end
    end ++
    case System.get_env("HEPH_CALIBRATION_MIN_SAMPLE", "") |> String.trim() do
      "" ->
        []

      text ->
        case Integer.parse(text) do
          {count, ""} when count >= 1 ->
            [calibration_min_sample: count]

          _ ->
            raise "HEPH_CALIBRATION_MIN_SAMPLE must be a whole number of labels, at least 1, not #{inspect(text)}"
        end
    end ++
    case System.get_env("HEPH_CALIBRATION_REPEATS", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [calibration_repeats: repositories]
    end ++
    case System.get_env("HEPH_CALIBRATION_REPEAT_EXTRA", "") |> String.trim() do
      "" ->
        []

      text ->
        case Integer.parse(text) do
          {count, ""} when count in 1..5 ->
            [calibration_repeat_extra: count]

          _ ->
            raise "HEPH_CALIBRATION_REPEAT_EXTRA must be a whole number from 1 to 5, not #{inspect(text)}"
        end
    end ++
    case System.get_env("HEPH_CALIBRATION_REPEAT_SUBJECTS", "") |> String.trim() do
      "" ->
        []

      text ->
        case Integer.parse(text) do
          {count, ""} when count in 1..50 ->
            [calibration_repeat_subjects: count]

          _ ->
            raise "HEPH_CALIBRATION_REPEAT_SUBJECTS must be a whole number from 1 to 50, not #{inspect(text)}"
        end
    end ++
    case System.get_env("HEPH_CLOSURES", "")
         |> String.split(",", trim: true)
         |> Enum.map(&String.trim/1) do
      [] -> []
      repositories -> [closures: repositories]
    end ++
    case whole_number.("HEPH_COMPLETENESS_INTERVAL_HOURS", 1..8760) do
      nil -> []
      hours -> [completeness_interval_hours: hours]
    end ++
    case whole_number.("HEPH_COMPLETENESS_RECHECKS", 0..100) do
      nil -> []
      times -> [completeness_rechecks: times]
    end ++
    case System.get_env("HEPH_ATHENAEUM_REF", "") do
      "" -> []
      ref -> [athenaeum_ref: ref]
    end

# The commit the image was built from, so a workload can say which build of the control plane
# made it. The image sets it at build time; a run outside the image has none, and says so.
case System.get_env("HEPH_BUILD_COMMIT", "") do
  "" -> :ok
  commit -> config :control_plane, :build_commit, commit
end

# When that commit was made, so a person can see how old the build was.
case System.get_env("HEPH_BUILD_COMMIT_TIME", "") do
  "" -> :ok
  time -> config :control_plane, :build_commit_time, time
end

if settle != [] do
  config :control_plane, :settle, settle
end
