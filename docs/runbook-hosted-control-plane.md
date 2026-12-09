# Running the control plane on Fly with Neon

How the hosted control plane is deployed, checked, rolled back and fixed. The decision
behind it is [ADR 0037](adr/0037-a-hosted-control-plane-serves-executors-that-run-on-the-developers-machines.md);
what the control plane does with webhooks is
[ADR 0039](adr/0039-the-control-plane-learns-from-webhooks-and-polls-only-as-a-backstop.md); its
settings are in [the control plane's README](../control-plane/README.md).

Each step says who does it. Steps marked **you** create an account, change the GitHub App or
hold a secret, and nobody else can do them. Everything else runs in CI.

Anything in this document that was inferred rather than read from the code or observed is
marked *(inferred)* or *(unverified)*. The first live run has been made; points it did not exercise are still marked.

## What is deployed

| Environment | Fly app | Neon | Made by |
| --- | --- | --- | --- |
| production | `hephaestium-control-plane` | project `hephaestium` (`damp-bar-96968173`), default branch `production` | `deploy-production.yml`, from `main` |
| preview, one per pull request | `heph-cp-pr-<branch>` | a branch `preview/<branch>` of project `hephaestium-staging` (`cool-mode-78714280`), made from its `production` branch | CI, deleted when the pull request closes |

Both Fly apps are in the Fly organisation the other projects use (`personal`, by what
thestacks's scripts pass to Fly), region `fra`, matching Neon's `aws-eu-central-1`. The
production app name is the one already in `control-plane/fly.toml`; keep it. Neon is Postgres 18,
as are CI and development, see [the Postgres version](#the-postgres-version).

No connection string is ever typed or pasted. CI asks the Neon API for the pooled and the direct
string of the branch it is deploying and gives them to Fly with `fly secrets set`, on every
deploy. To change any secret, change the GitHub Actions secret and deploy again.

## How the control plane reaches GitHub (read this first)

From the code, not from the documents:

- **Signing in** uses the App's client id and client secret only (`ControlPlane.Api.GitHubLogin.Http`). It
  exchanges the code for a user token and reads `GET /user`. No private key is read.
- **Everything else the control plane does on GitHub** (intake, settling, merging, comments,
  checks, the collaborator-permission check a reply makes) runs `gh api` as a child process
  (`ControlPlane.GitHub`). `gh` takes its identity from `GH_TOKEN` in the environment. With the
  control plane's own App configured (`HEPH_APP_ID` and `HEPH_APP_KEY`, the `hephaestium-cp` App
  that is also the webhook and login App), each call about a repository is made with a
  short-lived token of that App's installation on the repository, minted and renewed by the
  control plane and handed to `gh` as `GH_TOKEN` for that one call; a repository the App is not
  installed on is refused, naming it. Without it, `gh` uses the `GH_TOKEN` it was given, which
  is how a laptop runs: the signed-in `gh`.
- **The review App** (`HEPH_REVIEW_APP_ID`, `HEPH_REVIEW_APP_KEY`) is a second App, a reviewer's: it
  mints a per-repository installation token, for approving a pull request only.
- **A reply** (comment and ready label) is made with the signed-in person's user token, passed
  to `gh` as `GH_TOKEN` for that one request. It also needs the control plane's own identity,
  because the permission check (`collaborators/<login>/permission`) is made as the control plane.
- **`heph`** is run by intake to build a workload (`heph workload`), and it reads GitHub with the
  same `gh`.

What the hosted skeleton therefore has, as of this change:

| Needed | State |
| --- | --- |
| `gh` in the image | In the image: GitHub's own release, pinned by version and checked against its checksum (`GH_VERSION` in `control-plane/Dockerfile`). Debian's package is not used, because its `gh` lacks `--slurp`. |
| An identity for `gh` | **The control plane's own App**, `hephaestium-cp`: set `HEPH_APP_ID` (an Actions variable) and `HEPH_APP_KEY` (a secret, its private key) and each call is made with a token of its installation on that repository. Comments, labels and merges then appear as the App, which is not a person, so a label it applies is not read as anyone's approval. A fine-grained personal access token in `GH_TOKEN` (`CONTROL_PLANE_GH_TOKEN`) remains as the fallback for a deploy with no App; if you use it, use a dedicated machine account, not your own. A call that names no repository (the signed-in user) is made with `gh`'s own credential. |
| `heph` in the image | In the image at `/usr/local/bin/heph`, and `HEPH_BIN` points to it. Intake builds every workload with `heph workload`. |

**Moving production from the personal token to the App.** The App's repository permissions are
the table above; install it on the repositories in `HEPH_REPOSITORIES`. Then, in order:
set the variable `HEPH_APP_ID` and the secret `HEPH_APP_KEY` (the downloaded private key, whole),
deploy, and check that a ticket labelled ready opens a pull request, as the App. Only then delete
the secret `CONTROL_PLANE_GH_TOKEN`: the deploy takes the App's id and key together, or the
token, and refuses to run with neither. `HEPH_REVIEW_APP_*` stays the reviewer, which only
approves.

## Prerequisites (you)

1. **Accounts**: the Fly organisation (`personal`), the Neon organisation
   `org-purple-pond-98438335`, both already yours. GitHub: owner of the App and of the repository.
2. **Neon**: the projects `hephaestium` and `hephaestium-staging` exist (Postgres 18,
   `aws-eu-central-1`). Make one API key per project (Neon console, Account settings, API keys) and
   keep it for step 5. Nothing else is done by hand in Neon.
3. **Fly**: make a token that can create and destroy apps in the organisation:
   `fly tokens create org --org personal --expiry 8760h`. Keep it for step 5. *(unverified: the
   flag spelling is from Fly's CLI help as remembered; `fly tokens create --help` is
   authoritative.)* thestacks and gazebolang use the same kind of token.
4. **The production Fly app**: `fly apps create hephaestium-control-plane --org personal`.
   Previews are created by CI; production is created once, by you, so that a typo in a workflow
   cannot create it under another name.
5. **GitHub Actions secrets**, in the repository's settings. Names follow thestacks's where one
   exists.

   | Secret | Scope | What it is |
   | --- | --- | --- |
   | `FLY_API_TOKEN` | repository | from step 3 |
   | `NEON_STAGING_API_KEY`, `NEON_STAGING_PROJECT_ID` | repository | the staging project's key and `cool-mode-78714280` |
   | `NEON_PRODUCTION_API_KEY`, `NEON_PRODUCTION_PROJECT_ID` | environment `production` | the production project's key and `damp-bar-96968173` |
   | `HEPH_API_SECRET_KEY_BASE` | one per environment (`production`, `preview`) | `openssl rand -base64 48`. Different in each, so a session from one is no good in the other. |
   | `HEPH_API_GITHUB_CLIENT_ID`, `HEPH_API_GITHUB_CLIENT_SECRET` | per environment | the App's, see below. A preview needs them because the API refuses to start without them. |
   | `HEPH_WEBHOOK_SECRET` | `production` only | `openssl rand -hex 32`. The same value goes into the App. |
   | `HEPH_APP_ID` (variable), `HEPH_APP_KEY` | `production` | the control plane's own App, see above. With these set no personal token is needed. |
   | `CONTROL_PLANE_GH_TOKEN` | `production`, until the App is set | the machine account's fine-grained token, see above. Set on Fly as `GH_TOKEN`; delete it once a ticket has opened a pull request as the App. |
   | `HEPH_REVIEW_APP_KEY` | `production`, optional | the review App's private key, only if it is to approve from the hosted control plane. Set with `HEPH_REVIEW_APP_ID` (a variable, below). Never printed. |

   Variables (not secrets), environment `production`. `HEPH_API_ALLOWED_LOGINS` and
   `HEPH_REPOSITORIES` are required by the deploy; each other one is optional and passed to the
   control plane only when set, so a deployment that leaves one out behaves as it did without it.
   The table is made from `deploy/settings.txt` by `scripts/render-settings-tables.sh --write`;
   change the setting there, never here.

   <!-- settings:begin classes=variable ; generated from deploy/settings.txt by scripts/render-settings-tables.sh, do not edit between the markers -->
   | Setting | Class | Kind | Default | What it is |
   | --- | --- | --- | --- | --- |
   | `HEPH_API_ALLOWED_LOGINS` | variable | `text` | none | The GitHub logins that may sign in, comma-separated |
   | `HEPH_REPOSITORIES` | variable | `repositories` | none | The repositories whose tickets are taken in |
   | `HEPH_APP_ID` | variable | `text` | none | The id of the App the control plane acts as |
   | `HEPH_REVIEW_APP_ID` | variable | `text` | none | The id of the review App |
   | `HEPH_ATHENAEUM_REF` | variable | `text` | none | The Athenaeum release lenses and skills are read from |
   | `HEPH_REVISIONS` | variable | `int:0-` | none | Revisions a failing pull request gets |
   | `HEPH_RERUNS` | variable | `int:0-` | none | Re-runs of a cancelled check |
   | `HEPH_WORKLOAD_TIMEOUT` | variable | `int:60-14400` | `3600` | Seconds a workload may run |
   | `HEPH_DIAGNOSE` | variable | `flag:on/off` | `on` | off stops failed runs being diagnosed |
   | `HEPH_HARNESS_REPOSITORY` | variable | `repository` | none | Where a cause that stops several tickets is proposed |
   | `HEPH_REVIEWS` | variable | `repos` | none | Repositories whose pull requests are reviewed under lenses |
   | `HEPH_COMPLETENESS` | variable | `repos` | none | Repositories whose merged tickets are judged complete or not |
   | `HEPH_CLOSURES` | variable | `repos` | none | Repositories where a ticket is closed when its verdict is met; each must also be in HEPH_COMPLETENESS |
   | `HEPH_AUTOMERGE` | variable | `repos` | none | Repositories whose approved, green pull requests are merged |
   | `HEPH_OPEN_LIMIT_MULTIPLIER` | variable | `multiplier` | `1.5` | Open tickets as a multiple of the connected slots |
   | `HEPH_PROVEN_SLOTS` | variable | `int:1-64` | `1` | The most slots a worker is counted at, after a passing soak |
   | `HEPH_INTEGRATION` | variable | `repos` | none | Repositories whose epics are delivered on one integration branch |
   | `HEPH_SUBAGENTS` | variable | `repos` | none | Repositories whose runs may start subagents |
   | `HEPH_SEARCH` | variable | `repos` | none | Repositories whose runs may search the web |
   | `HEPH_FETCH_DOMAINS` | variable | `hosts` | none | Hosts a run may fetch a page from, where it may search |
   | `HEPH_OBSERVE` | variable | `observe` | none | Named read-only observations a run may make, as owner/name=one+two |
   | `HEPH_SLO_NOTICE_REPOSITORY` | variable | `repo` | none | The one repository a burnt service-level budget is told in |
   | `HEPH_SLO_OBJECTIVES` | variable | `kv` | `window_days=28,delivery=0.8,merge=0.8,merge_hours=24,waste=0.35,availability=0.99,spend_usd=10.0` | The objectives of the service levels, replacing the defaults one by one |
   | `HEPH_OTEL_ENDPOINT` | variable | `url` | none | Where the spans of each run are sent, as OTLP over HTTP |
   | `HEPH_SKILL_JUDGEMENT` | variable | `repos` | none | Repositories whose runs have each skill they loaded judged as followed or not |
   | `HEPH_ACTION_JUDGEMENT` | variable | `repos` | none | Repositories whose runs have what they did judged, before the push, as serving the ticket or not |
   | `HEPH_CALIBRATION_GATE` | variable | `repos` | none | Repositories where a judge below its threshold cannot block or approve alone |
   | `HEPH_CALIBRATION_MIN_AGREEMENT` | variable | `share` | `0.8` | The share of a person's labels a judge must agree with |
   | `HEPH_CALIBRATION_MIN_SAMPLE` | variable | `int:1-` | `20` | The labels a judge needs before it can be below its threshold |
   | `HEPH_CALIBRATION_REPEATS` | variable | `repos` | none | Repositories whose labelled lens readings and completeness verdicts are judged again on purpose, to measure the flip rate; each repeat is a paid judgement |
   | `HEPH_CALIBRATION_REPEAT_EXTRA` | variable | `int:1-5` | `1` | The most extra judgements of one input that are ever asked for |
   | `HEPH_CALIBRATION_REPEAT_SUBJECTS` | variable | `int:1-50` | `5` | The most inputs asked again in one hourly run |
   <!-- settings:end -->

   What more there is to know of each variable:

   - `HEPH_API_ALLOWED_LOGINS`: the logins that may sign in, comma-separated
   - `HEPH_REPOSITORIES`: the repositories whose tickets are taken in, `erinversfeldcodes/hephaestium` and others, comma-separated
   - `HEPH_REVIEW_APP_ID`: the review App's id; needs `HEPH_REVIEW_APP_KEY` too
   - `HEPH_ATHENAEUM_REF`: the Athenaeum release lenses and skills are read from
   - `HEPH_SUBAGENTS`, `HEPH_SEARCH`, `HEPH_FETCH_DOMAINS`: what a run's agent may reach beyond its workspace, each off until a person lists the repositories (ADR 0047): subagents, a search of the web, and the hosts a page may be fetched from
   - `HEPH_SKILL_JUDGEMENT`: repositories whose runs have each skill they loaded or were given judged as followed or not, after the run, by a short paid call for each skill (ADR 0056); off until a person lists the repositories
   - `HEPH_ACTION_JUDGEMENT`: repositories whose runs that change code have each call that could change or reach something judged, before anything is pushed, by one short paid call: a call judged to do what the ticket did not ask for ends the run as failed with the workspace kept (ADR 0065); off until a person lists the repositories, and a person should read its false stops on the run page before trusting it
   - `HEPH_CALIBRATION_GATE`, `HEPH_CALIBRATION_MIN_AGREEMENT`, `HEPH_CALIBRATION_MIN_SAMPLE`: where a judge below its threshold cannot block or approve alone (ADR 0056), the share of a person's labels it must agree with (0.8) and how many labels it needs first (20); the gate is off until a person lists the repositories
   - `HEPH_INTEGRATION`: repositories whose epics are delivered on an integration branch, `epic/<number>`, with one pull request for the whole epic (ADR 0051); an epic's own label `heph:integration` or `heph:per-child` overrides it
   - `HEPH_SLO_NOTICE_REPOSITORY`, `HEPH_SLO_OBJECTIVES`: the service levels (ADR 0053): the one repository (the deploy script checks it is within `HEPH_REPOSITORIES`) where a burnt budget is told as a ticket (off until named), and `key=value,key=value` objectives that replace the defaults one by one
   - `HEPH_OTEL_ENDPOINT`: where the spans of each run (a workload and its steps and gates, with what each cost) are sent as OTLP over HTTP, such as `https://collector.example:4318`; nothing is sent until it is set, and a collector that is down loses spans and nothing else (ADR 0062)
   - `HEPH_OBSERVE`: the read-only observations of live systems a run may make, named per repository as `owner/name=one+two` (ADR 0048); each is defined, with its own least-privilege identity, on the machine that runs work, in the file `HEPH_OBSERVATIONS_FILE` names
   - `HEPH_OPEN_LIMIT_MULTIPLIER`, `HEPH_PROVEN_SLOTS`: optional variables: open tickets as a multiple of the slots (1.5), and the most slots a worker is counted at (1) until a soak has passed at more
   - `HEPH_REVISIONS`: how many revisions a pull request gets
   - `HEPH_WORKLOAD_TIMEOUT`: seconds a workload may run, 60 to 14400 (3600)
   - `HEPH_DIAGNOSE`: `off` stops failed runs being diagnosed
   - `HEPH_HARNESS_REPOSITORY`: the repository a cause that stops several tickets is proposed in
   - `HEPH_RERUNS`: how many times a cancelled check is re-run
   - `HEPH_REVIEWS`: repositories whose pull requests are reviewed under lenses
   - `HEPH_COMPLETENESS`: repositories whose merged tickets are judged
   - `HEPH_CLOSURES`: repositories where a ticket is closed when its verdict is met (each must also be in `HEPH_COMPLETENESS`; the deploy refuses one that is not)
   - `HEPH_AUTOMERGE`: repositories whose green, approved pull requests are merged

   One more variable is read by no deploy: `HEPH_PROBE_URL`, a repository variable that
   `.github/workflows/probe.yml` asks every fifteen minutes (the production host when unset), with
   `scripts/check-control-plane.sh`, see [control plane down](runbooks/control-plane-down.md).

   Every setting, with its kind and default, is listed once in `deploy/settings.txt`. The deploy checks
   each one that is set by its kind and range, and the settings that name repositories (the
   [control plane's README](../control-plane/README.md#settings) says which) may name only
   repositories in `HEPH_REPOSITORIES`; the deploy stops before changing anything if one is not
   right, naming the variable and never its value. `scripts/check-settings.sh` fails in CI when this
   section, that README, `runtime.exs` or `deploy-production.yml` disagrees with the file. The
   settings that are set on the machine and not by a deploy (the database pool, the log level,
   the lease and the like) are in the README's table and not here.

   Create the two environments, `production` and `preview`, under Settings, Environments. Put a
   required reviewer on `production` if you want a pause before it deploys.

## GitHub App settings (you)

One App signs people in and delivers webhooks to the production control plane. Everything below
is derived from the code unless marked *(inferred)*. `<base>` is `https://hephaestium-control-plane.fly.dev`
or the domain that replaces it, and must equal `HEPH_API_BASE_URL` with no trailing slash.

**Identifying and authorizing users**

| Setting | Value | Why |
| --- | --- | --- |
| Callback URL | `<base>/auth/callback` | `Auth.callback`; the redirect URI the login sends is exactly `<base>/auth/callback` |
| Request user authorization (OAuth) during installation | off *(inferred: the flow starts from `/auth/login`, not from an install)* | |
| Expire user authorization tokens | **on** *(inferred)*, or off | The user token is kept, sealed, in a cookie for the session's eight hours (`Session.start`, `Session.user_token`). The code reads only `access_token` from GitHub's answer and never a refresh token, so an expiring token (GitHub gives it eight hours *(unverified)*) lapses with the session, and a reply made after it lapses is a 401 that says to sign in again (`Reply`). Off keeps a non-expiring user token in a cookie; on is the safer of the two. |
| Setup URL, Redirect on update | empty | nothing reads it |
| Device flow | off | the worker's device token is the control plane's own, not GitHub's |

The login asks for no scopes (`allow_signup=false`, no `scope` in `Auth.login`).

**Webhook**

| Setting | Value |
| --- | --- |
| Active | on |
| Webhook URL | `<base>/webhooks/github` |
| Content type | `application/json` (the receiver decodes the raw body as JSON, `Webhook.normalise`) |
| Secret | the value of `HEPH_WEBHOOK_SECRET` |
| SSL verification | enabled |

**Subscribed events**, six, from `ControlPlane.GitHub.Webhook`: `Issues`, `Issue comment`,
`Pull request`, `Pull request review`, `Check run`, `Push`. Anything else is acknowledged and
dropped.

**Repository permissions**, from the calls `ControlPlane.GitHub.Tracker` and
`ControlPlane.GitHub.CodeHost` make *(the mapping from endpoint to permission is from GitHub's
documentation as remembered, not read in this repository, so each is inferred)*:

| Permission | Level | What needs it |
| --- | --- | --- |
| Metadata | read | always granted; repository reads, `collaborators/<login>/permission`, branch rules |
| Issues | read and write | list and read tickets, events, comments and labels; create and close issues; labels; comments (on a ticket, and on a pull request, which GitHub treats as an issue); sub-issues and dependencies; the person's reply |
| Pull requests | read and write | read a pull request, its files and reviews; the merge |
| Contents | read and write | read files at a ref, `compare`; the squash merge also needs it |
| Checks | read | check runs and their annotations |
| Actions | read and write | a job's log (read), a job re-run (write) |
| Administration | none *(inferred: reading `rules/branches/<branch>` needs no more than read access to the repository)* | |

**User permissions (user-to-server)**: none to ask for. A user token can do at most what the App's
repository permissions above allow and the person may do, so the reply's two calls (comment, and
`POST .../labels`) need only Issues write. The `GET /user` that names the person needs nothing
*(inferred)*.

The control plane's own `gh` calls run as the App when `HEPH_APP_ID` and `HEPH_APP_KEY` are set,
with a token of its installation on the repository, and as the `GH_TOKEN` token when they are not
(see the first section). Everything above is what the App needs for both.

**Where each credential goes**

- Client id and a client secret (Generate a new client secret): into the two Actions secrets
  `HEPH_API_GITHUB_CLIENT_ID` and `HEPH_API_GITHUB_CLIENT_SECRET` of the `production` environment.
- Webhook secret: `HEPH_WEBHOOK_SECRET`.
- The App's private key (Generate a private key): `HEPH_APP_KEY`, the secret the control plane
  signs its installation-token requests with. It is never the review App's key (`HEPH_REVIEW_APP_KEY`):
  the reviewer is a separate App, which only approves.

**Which installation**: install the App on the account that owns the repositories, on the
repositories in `HEPH_REPOSITORIES` only. Webhooks arrive for the repositories the App is
installed on, and the control plane drops those not in `HEPH_REPOSITORIES`.

### What works for previews

Finding, not a guess: the App has one webhook URL and one list of callback URLs, and every
preview has its own host name.

- **Webhooks**: the App's single URL is production's. A preview receives none, so it never has
  `HEPH_WEBHOOK_SECRET`, and its route does not exist. Redirecting the App's webhook to a preview
  would take production's deliveries away.
- **Login**: GitHub accepts a redirect URI only if it is one of the App's callback URLs. The list
  is short *(unverified: GitHub's documentation says up to ten for an App)* and a preview's
  host is new each time, so a preview cannot be added to it. A sign-in attempted on a preview
  ends on GitHub's "redirect_uri is not associated with this application".
- **Repositories**: a preview must not read or write the real repositories. It has no
  `HEPH_REPOSITORIES`, no `GH_TOKEN` and no App key, so intake and settling have nothing to act on, and two
  control planes do not work the same tickets.

So a preview proves that the image builds, migrates the branch's database, starts, serves the
dashboard and answers `401` where it should. It does not prove sign-in, a webhook or a worker's
claim, which need a signed-in person. **Recommendation:** accept that, and prove those on
production the first time (a rollback restores the previous release). If a preview that signs
in is wanted later, the cost is a second, separate App whose callback is one fixed hostname, and
previews would have to share that hostname; that is a change to how previews are named and is
not done here.

## Deploy

CI does this. **You** do it once by hand only to find the first thing that goes wrong sooner:

```sh
# from the repository root; the production Fly app and its secrets must already exist
fly deploy --config control-plane/fly.toml --ha=false
```

The workflow runs the same command after setting the secrets, and the first time it is the same
as the first deploy in [the checklist](#verify).

1. **Production**: push to `main`, or run `deploy-production.yml` by hand. It reads the
   production Neon project's default branch, gets its pooled and direct strings from the Neon
   API, sets the Fly secrets (`DATABASE_URL`, `HEPH_MIGRATION_DATABASE_URL`, `HEPH_API_SECRET_KEY_BASE`,
   `HEPH_API_GITHUB_CLIENT_ID`, `HEPH_API_GITHUB_CLIENT_SECRET`, `HEPH_WEBHOOK_SECRET`, `GH_TOKEN` or
   `HEPH_APP_ID` and `HEPH_APP_KEY`, `HEPH_API_ALLOWED_LOGINS`, `HEPH_REPOSITORIES`, the review App's two and each of the optional settings above that is set), then runs
   `fly deploy`. The release command, `/app/bin/migrate`, runs on a temporary machine from the new
   image first, over the direct string; if it fails the old version keeps serving.
2. **A preview**: opening or updating a pull request runs the checks, then, if they pass, makes
   the Fly app and the Neon branch for it and deploys. Closing the pull request deletes both. A
   preview uses `control-plane/fly.preview.toml`: its recurring jobs are off
   (`HEPH_RECURRING_JOBS = "off"`), its machine stops when idle and starts on a request, and it has
   no database health check, so its Neon compute suspends when nobody is using it. A daily sweep
   deletes any preview that no open pull request owns, and any whose pull request has had no push
   for two days; the next push makes it again.

What is in `control-plane/fly.toml`, and why:

- `[http_service]` with `internal_port = 4000` (the API: login, dashboard, `/worker/*`,
  `/webhooks/github`); `force_https`; `auto_stop_machines = "off"`, `min_machines_running = 1`, one
  machine (`--ha=false`), because the control plane holds the queues and the long polls and a
  stopped machine drops deliveries. Port 8080, the health listener, is not exposed.
- `HEPH_API_BASE_URL` is a placeholder for the production host. CI overrides it with the preview's
  own address.
- `HEPH_EXECUTOR_LINK = "workers"`, so executors on developers' machines run the work. The
  long poll waits 25 seconds (`HEPH_CLAIM_WAIT_SECONDS`); Fly's idle timeout is not set in the file
  and is believed to be longer *(unverified, the first claim through the public address shows
  it; if a claim ends early, lower the wait)*.

### Secrets, and what `_FILE` means on Fly

Fly gives a secret to the machine as an environment variable. The control plane reads these as
variables: `DATABASE_URL`, `HEPH_MIGRATION_DATABASE_URL`, `HEPH_API_SECRET_KEY_BASE`,
`HEPH_API_GITHUB_CLIENT_ID`, `HEPH_API_GITHUB_CLIENT_SECRET`, `HEPH_REVIEW_APP_KEY`, and now
`HEPH_WEBHOOK_SECRET` (it used to be readable only from a file named by
`HEPH_WEBHOOK_SECRET_FILE`, which Fly cannot supply without writing a file at boot). The `_FILE`
variants stay for the laptop. Setting both `HEPH_WEBHOOK_SECRET` and `HEPH_WEBHOOK_SECRET_FILE`
stops the start. A variable cannot be rotated without a restart; `fly secrets set` restarts the
machine.

## Verify

Against production, in this order. Each step names what a pass looks like.

1. **Health**: `curl -sS https://<host>/` answers `200` (the dashboard's page), and `scripts/check-control-plane.sh https://<host>` passes: it asks `/api/health`, which answers only while the database does too. The health listener
   is private: `fly ssh console -a hephaestium-control-plane -C "wget -qO- localhost:8080/health"`
   *(unverified: the image has no `wget`; use `fly ssh console` and `/app/bin/control_plane rpc`
   if it is missing)*. `fly status` shows the machine passing both checks.
2. **Unauthenticated surface**: `curl -si https://<host>/api/tickets` is `401`;
   `curl -si https://<host>/worker/claim -X POST` is `401`; `curl -si https://<host>/webhooks/github -X POST -d '{}'` is `401`.
3. **Login with the allowlist**: open `https://<host>/auth/login` in a browser, sign in as a login
   in `HEPH_API_ALLOWED_LOGINS`; you land on the dashboard and `/api/session` says your login.
   Sign in as a login not on the list: `403`. A wrong callback shows GitHub's "redirect_uri" error:
   the App's callback does not equal `<HEPH_API_BASE_URL>/auth/callback`.
4. **Dashboard**: the tickets page loads and lists nothing yet without an error.
5. **Make a device token**: on the dashboard's Workers page, name one and make it. The page shows
   the token once, with the file to save it to (`~/.config/hephaestium/worker-token`, mode 600)
   and the `heph worker` command. Reload: the token is not shown again.
6. **`heph worker` enrols and makes a first claim**:
   `heph worker --control-plane https://<host>`. It prints nothing and stays running with no
   error apart from one start-up line that says where agents run; a `204` claim every 25 seconds is normal; the Workers page shows the token
   connected now. A wrong token ends with "does not accept the device token".

   Three things about the machine the worker runs on:

   - A worker runs agents only in a container (ADR 0064). Start it with
     `heph worker --control-plane https://<host> --container IMAGE` (or set `HEPH_CONTAINER`;
     `HEPH_CONTAINER_NETWORK` and `HEPH_CONTAINER_PROXY`, or `--container-open-network`, say what
     the container can reach), or, knowing that the agent then has no filesystem or network
     boundary, with `--uncontained`. With neither, the start-up line says no image is set and
     every workload fails at once with "this worker runs agents only in a container". The start-up
     line is the first line of the worker's log; `--uncontained` is named in it.

   - The image must hold the command check at `/usr/local/bin/heph-hook`, of the same release as
     the executor and for the image's CPU architecture (`linux-arm64` or `linux-x86_64` in the
     release). Without it, each workload fails before the agent starts and the message names the
     image, the path, both versions and the architecture. How to build the image, with a
     Dockerfile and each message, is [The worker image](isolation.md#the-worker-image); a built
     image and `scripts/build-worker-image.sh` are [the worker image](worker-image.md).

   - If the worker will work on a private repository, run `gh auth setup-git` once first, so
     that `git` uses `gh`'s credentials for clones and pushes; without it the worker's `git`
     is refused on the private repository.
   - If `heph` is not installed, run it from the repository's build output:
     `cargo build --release -p heph`, then `target/release/heph worker --control-plane https://<host>`
     from the repository root.
7. **A webhook delivery**: open the App's settings, the Advanced tab, and its Recent Deliveries
   list. Redeliver the `ping` or the latest delivery. The response column shows the status the
   control plane answered:
   - `202`: the signature was valid and the delivery was kept (`accepted`) or deliberately
     dropped (`ignored`, for an event or repository not listed). This is a pass.
   - `401`: the signature did not verify; the secret in the App differs from `HEPH_WEBHOOK_SECRET`.
   - `503`: the control plane has no webhook secret.

   Then label a ticket in a listed repository `heph:ready`: a new delivery shows `202` and
   `fly logs` has no `missed delivery`.
8. **A reply shows the person as the actor**: when a run has ended blocked with a question,
   answer it on the dashboard. On GitHub the ticket's event list shows the `labeled` event with
   *you* as the actor, and the comment is yours. This is the check ADR 0037 asks for before the
   reply is relied on. It also needs the control plane's own identity (its App, or the `GH_TOKEN`)
   to have write access to the repository, for the permission check.

## Roll back

`fly releases -a hephaestium-control-plane` lists releases; `fly deploy -a hephaestium-control-plane --image <the previous release's image> --ha=false --config control-plane/fly.toml`
runs the previous image. A migration the new release made stays: migrations are additive in this
repository, and for the data, Neon's point-in-time restore (project, Restore, to a time before
the deploy) is the way back. Take the restore into a new branch first and look at it. Restoring
the production branch in place discards what was written since.

## Rotate the App key, the secrets

- A secret: change the Actions secret, run `deploy-production.yml`.
- The webhook secret: change it in the App's settings and in `HEPH_WEBHOOK_SECRET` together, then
  deploy; deliveries between the two are `401` and are redelivered by hand from the App's
  Advanced tab.
- `HEPH_API_SECRET_KEY_BASE`: signs everyone out and breaks every sealed user-token cookie.
- An App's private key (the control plane's own, `HEPH_APP_KEY`, or the review App's,
  `HEPH_REVIEW_APP_KEY`): make a new key in that App, set the secret, deploy, delete the old key in
  the App.

## The Postgres version

`flake.nix` names the major version once. CI's tests, migrate check and image check start their
server from it (`scripts/ci-postgres.sh`), the Rust tests start theirs from its programs, and
`nix develop` gives the same programs to a machine. The deploy asks Neon which version the project
runs and stops, before changing anything, when the major differs.

Seen on 2026-12-01: the preview deploy of pull request 565 migrated a branch of Postgres 18, and the
control plane's and the Rust suites passed against 18.7 on a developer's machine. Not seen on 18: Oban
and Postgrex through the pooled connection string under real load, and whether the connection
strings' `?sslmode=require` needs the stripping CI does *(both unverified)*. If queries fail with
"prepared statement does not exist", the Repo needs `prepare: :unnamed`, a one-line change.

## What is expected to go wrong first

In the order they are likely:

1. The deploy's secret step fails because a GitHub Actions secret or variable is not set: the
   script names the missing one and stops before it touches Fly.
2. `HEPH_API_BASE_URL` does not equal the App's callback host: GitHub's `redirect_uri` error at
   login. Fix whichever is wrong.
3. The release command fails on Neon: a migration, the pooled string used by mistake (an advisory
   lock needs the direct one), or an 18-only difference above.
4. `fly deploy` marks the machine unhealthy: the `/` check needs `HEPH_API_STATIC_DIR`, which the
   image sets; the health check on 8080 needs the database.
5. A claim ends early through the public address: the proxy's idle timeout.
6. A webhook delivery is `401`: the secret differs between the App and the Actions secret. `503`:
   the control plane has no secret (variable not set).
7. A job fails with `gh could not be run` or `heph could not be run`: the binary is missing or
   not executable on the machine the job ran on; both are in the image.
