#!/usr/bin/env bash
# Tests for the deploy, cleanup and sweep scripts, against stand-ins for `fly`, `curl` and `gh`
# that record what they were asked and answer from fixtures. Nothing here reaches Fly, Neon or
# GitHub. What this proves is what the scripts ask for and refuse; it does not prove that the
# real services answer as the fixtures do.
# The assertions read `$?` of the condition above them, and a failed one is reported, not fatal.
# shellcheck disable=SC2319,SC2251,SC2030,SC2031
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() {
  echo "FAIL $1" >&2
  failures=$((failures + 1))
}
# expect <description> <status>: the status is 0 when the thing held.
expect() {
  if [[ $2 -eq 0 ]]; then pass "$1"; else fail "$1"; fi
}

# ---- the stand-ins -------------------------------------------------------------------------
bin=$scratch/bin
mkdir -p "$bin"
export CALLS=$scratch/calls
export FIXTURES=$scratch/fixtures
mkdir -p "$FIXTURES"

cat >"$bin/fly" <<'STUB'
#!/usr/bin/env bash
echo "fly $*" >>"$CALLS"
case "$1 $2" in
  "status --app") grep -qxF "$3" "$FIXTURES/apps-existing" 2>/dev/null ;;
  "apps create") echo "$3" >>"$FIXTURES/apps-existing" ;;
  "apps list") cat "$FIXTURES/apps-list.json" ;;
  "machines list") cat "$FIXTURES/machines-$4.json" 2>/dev/null || echo '[]' ;;
  "ips list" | "ips allocate-v4" | "ips allocate-v6")
    app="" prev=""
    for word in "$@"; do
      [[ $prev == --app ]] && app=$word
      prev=$word
    done
    case "$2" in
      # Answers as the real command does with --json: a shared IPv4 is typed "shared_v4".
      list)
        printf '['
        sep=""
        while read -r kind address _; do
          [[ $kind == v4 ]] && kind=shared_v4
          printf '%s{"Address":"%s","Type":"%s"}' "$sep" "$address" "$kind"
          sep=","
        done <"$FIXTURES/ips-$app.txt" 2>/dev/null
        printf ']\n'
        ;;
      allocate-v4) echo "v4 66.241.124.36" >>"$FIXTURES/ips-$app.txt" ;;
      allocate-v6) echo "v6 2a09:8280:1::1:0" >>"$FIXTURES/ips-$app.txt" ;;
    esac
    ;;
  *) : ;;
esac
STUB
cat >"$bin/curl" <<'STUB'
#!/usr/bin/env bash
out="" method=GET write=""
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
  case ${args[$i]} in
    -o) out=${args[$((i + 1))]} ;;
    -X) method=${args[$((i + 1))]} ;;
    -w) write=${args[$((i + 1))]} ;;
  esac
done
url=${args[$((${#args[@]} - 1))]}
echo "curl $method $url" >>"$CALLS"
echo "curl-args $*" >>"$CALLS"
status=200 body='{}'
case "$method $url" in
  "GET https://console.neon.tech/api/v2/projects/"*/branches) body=$(cat "$FIXTURES/branches.json") ;;
  "POST https://console.neon.tech/api/v2/projects/"*/branches) body='{"branch":{"id":"br-new","name":"x"}}' ;;
  "DELETE "*) body='{}' ;;
  *"connection_uri"*"pooled=true"*) body='{"uri":"postgresql://u:SECRETPW@ep-a-pooler.eu.neon.tech/neondb?sslmode=require"}' ;;
  *"connection_uri"*"pooled=false"*) body='{"uri":"postgresql://u:SECRETPW@ep-a.eu.neon.tech/neondb?sslmode=require"}' ;;
  # A project, asked after the branch and connection calls, whose paths are longer.
  "GET https://console.neon.tech/api/v2/projects/"*) body="{\"project\":{\"pg_version\":${NEON_PG_VERSION:-18}}}" ;;
  "GET https://"*"/api/session") status=${SESSION_STATUS:-401} ;;
  "GET https://"*"/") status=${ROOT_STATUS:-200} ;;
esac
if [[ -n $out && $out != /dev/null ]]; then printf '%s' "$body" >"$out"; elif [[ -z $out ]]; then printf '%s' "$body"; fi
[[ $write == *http_code* ]] && printf '%s' "$status"
exit 0
STUB
cat >"$bin/gh" <<'STUB'
#!/usr/bin/env bash
echo "gh $*" >>"$CALLS"
cat "$FIXTURES/open-prs.txt"
STUB
printf '#!/usr/bin/env bash\nexit 0\n' >"$bin/sleep"
chmod +x "$bin"/*

reset() {
  : >"$CALLS"
  find "${FIXTURES:?}" -type f -delete
  : >"$FIXTURES/apps-existing"
  echo '{"branches":[{"id":"br-parent","name":"production","default":true,"created_at":"2026-01-01T00:00:00Z"}]}' >"$FIXTURES/branches.json"
}

# run <script> <args...>: its output is in $scratch/out and its status in $status.
run() {
  local script=$1
  shift
  PATH="$bin:$PATH" "$here/$script" "$@" >"$scratch/out" 2>&1
  status=$?
}

export FLY_API_TOKEN=flytok HEPH_API_SECRET_KEY_BASE=sessionkey-value HEPH_API_GITHUB_CLIENT_ID=cid
export HEPH_API_GITHUB_CLIENT_SECRET=csecret-value
export NEON_STAGING_API_KEY=nstag NEON_STAGING_PROJECT_ID=proj-stag
export NEON_PRODUCTION_API_KEY=nprod NEON_PRODUCTION_PROJECT_ID=proj-prod
export HEPH_WEBHOOK_SECRET=hooksecret-value CONTROL_PLANE_GH_TOKEN=ghtoken-value
export HEPH_API_ALLOWED_LOGINS=octocat HEPH_REPOSITORIES=o/r DEPLOY_CHECK_SLEEP=0
unset PREVIEW_SUFFIX HEPH_REVIEW_APP_ID HEPH_REVIEW_APP_KEY FLY_APP HEPH_API_BASE_URL SESSION_STATUS

# ---- names ---------------------------------------------------------------------------------
# shellcheck source=lib/preview-names.sh
source "$here/lib/preview-names.sh"
derive_preview_names "Feature/Some_Long_Branch-Name-Exceeding-Thirty"
expect "a preview app name fits Fly's 30 characters" $((${#PREVIEW_APP} <= 30 ? 0 : 1))
[[ $PREVIEW_APP == heph-cp-pr-* && $PREVIEW_NEON_BRANCH == preview/* ]]
expect "the names carry the preview prefixes" $?
derive_preview_names "chore/x"
[[ $PREVIEW_APP == heph-cp-pr-chore-x ]]
expect "a branch is lower-cased and its slashes become dashes" $?
PREVIEW_SUFFIX=ci123456 derive_preview_names "feature/a-very-long-branch-name"
expect "a run suffix still fits" $((${#PREVIEW_APP} <= 30 ? 0 : 1))
[[ $PREVIEW_APP == *-ci123456 ]]
expect "a run suffix ends the name" $?
unset PREVIEW_SUFFIX
(derive_preview_names "///" 2>/dev/null) && r=0 || r=1
expect "a branch with nothing to name a preview by is refused" $((r == 1 ? 0 : 1))

# ---- deploy: refusals happen before anything is touched -------------------------------------
reset
(
  unset HEPH_API_SECRET_KEY_BASE
  run deploy-control-plane.sh preview --branch feat/x
  [[ $status -ne 0 ]] && grep -q "HEPH_API_SECRET_KEY_BASE" "$scratch/out" && ! grep -q . "$CALLS"
)
expect "a missing secret stops the deploy, naming it, before fly or neon is called" $?

reset
(
  unset HEPH_WEBHOOK_SECRET
  run deploy-control-plane.sh production
  [[ $status -ne 0 ]] && grep -q "HEPH_WEBHOOK_SECRET" "$scratch/out" && ! grep -q . "$CALLS"
)
expect "production refuses without the webhook secret, before anything is called" $?

reset
(
  export FLY_APP=heph-cp-pr-feat
  run deploy-control-plane.sh production
  [[ $status -ne 0 ]] && grep -q "preview's name" "$scratch/out"
)
expect "production refuses to deploy onto a preview's name" $?

reset
run deploy-control-plane.sh production
[[ $status -ne 0 ]] && grep -q "does not exist" "$scratch/out" && ! grep -q "apps create" "$CALLS"
expect "production does not create its own app" $?

# ---- deploy: the database's Postgres is the one the code is built and tested with ----------
pinned=$(sed -n 's/.*pkgs\.postgresql_\([0-9]*\);.*/\1/p' "$here/../flake.nix")
[[ $pinned =~ ^[0-9]+$ ]]
expect "the flake names one major version of Postgres" $?
for mode in "preview --branch feat/x" "production"; do
  reset
  (
    export NEON_PG_VERSION=$((pinned - 1))
    # shellcheck disable=SC2086
    run deploy-control-plane.sh $mode
    [[ $status -ne 0 ]] && grep -q "runs Postgres $((pinned - 1)), and flake.nix pins $pinned" "$scratch/out" &&
      ! grep -q "^fly \(apps create\|secrets\|deploy\)\|curl \(POST\|DELETE\)" "$CALLS"
  )
  expect "${mode%% *} refuses a database of another Postgres major, before anything is changed" $?
done

# ---- deploy: a preview ---------------------------------------------------------------------
reset
run deploy-control-plane.sh preview --branch feat/x
[[ $status -eq 0 ]]
expect "a preview deploys" $?
grep -q "^fly apps create heph-cp-pr-feat-x --org personal" "$CALLS"
expect "a preview's Fly app is made" $?
grep -q "^curl POST .*/projects/proj-stag/branches" "$CALLS"
expect "its Neon branch is made in the staging project" $?
grep -q "^fly secrets set --stage --app heph-cp-pr-feat-x DATABASE_URL=postgresql://u:SECRETPW@ep-a-pooler.eu.neon.tech/neondb HEPH_MIGRATION_DATABASE_URL=postgresql://u:SECRETPW@ep-a.eu.neon.tech/neondb " "$CALLS"
expect "the pooled string is DATABASE_URL and the direct one is the migration's, query strings dropped" $?
! grep "secrets set" "$CALLS" | grep -q "HEPH_WEBHOOK_SECRET\|GH_TOKEN\|HEPH_REPOSITORIES"
expect "a preview is given no webhook secret, token or repositories" $?
grep -q "^fly deploy --config control-plane/fly.preview.toml --app heph-cp-pr-feat-x --ha=false --yes --env HEPH_API_BASE_URL=https://heph-cp-pr-feat-x.fly.dev" "$CALLS"
expect "it deploys the one file with its own address" $?
! grep -q "SECRETPW\|sessionkey-value\|csecret-value" "$scratch/out"
expect "no secret is printed" $?

# A new app has no public address until one is allocated, and a deploy allocates one only the first
# time and only when the config then has a service; so the script asks for them itself.
alloc4=$(grep -n "^fly ips allocate-v4 --shared --app heph-cp-pr-feat-x" "$CALLS" | head -1 | cut -d: -f1)
alloc6=$(grep -n "^fly ips allocate-v6 --app heph-cp-pr-feat-x" "$CALLS" | head -1 | cut -d: -f1)
deploy_line=$(grep -n "^fly deploy" "$CALLS" | head -1 | cut -d: -f1)
[[ -n $alloc4 && -n $alloc6 && -n $deploy_line ]] && ((alloc4 < deploy_line && alloc6 < deploy_line))
expect "an app with no address is given a shared IPv4 and an IPv6 before it is deployed" $?
grep -q "^curl-args .*--resolve heph-cp-pr-feat-x.fly.dev:443:66.241.124.36 .*/api/session" "$CALLS"
expect "the check reaches the app through its allocated address, not through a DNS entry that may lag" $?
! grep "^fly ips list" "$CALLS" | grep -qv -- "--json"
expect "addresses are read from the JSON listing, whose shape does not depend on how the table is drawn" $?

reset
echo heph-cp-pr-feat-x >>"$FIXTURES/apps-existing"
printf 'v4 66.241.124.36\nv6 2a09:8280:1::1:0\n' >"$FIXTURES/ips-heph-cp-pr-feat-x.txt"
run deploy-control-plane.sh preview --branch feat/x
[[ $status -eq 0 ]] && ! grep -q "ips allocate" "$CALLS"
expect "an app that already has both addresses is given no more" $?

reset
echo '{"branches":[{"id":"br-parent","name":"production","default":true,"created_at":"2026-01-01T00:00:00Z"},{"id":"br-old","name":"preview/feat-x","created_at":"2026-01-02T00:00:00Z"}]}' >"$FIXTURES/branches.json"
echo heph-cp-pr-feat-x >>"$FIXTURES/apps-existing"
run deploy-control-plane.sh preview --branch feat/x
grep -q "^curl DELETE .*/branches/br-old" "$CALLS" && ! grep -q "apps create" "$CALLS"
expect "a second deploy replaces the earlier Neon branch and reuses the Fly app" $?

reset
echo '{"branches":[{"id":"br-x","name":"other"}]}' >"$FIXTURES/branches.json"
run deploy-control-plane.sh preview --branch feat/x
[[ $status -ne 0 ]] && grep -q "parent branch 'production' does not exist" "$scratch/out" && ! grep -q "secrets set" "$CALLS"
expect "a missing parent branch stops the deploy before any secret is set" $?

reset
ROOT_STATUS=502 run deploy-control-plane.sh preview --branch feat/x
[[ $status -ne 0 ]] && grep -q "did not answer 200 (last answer: 502, through the address 66.241.124.36)" "$scratch/out"
expect "a page that never answers 200 fails the deploy and says what it did answer, and by which address" $?

reset
SESSION_STATUS=200 run deploy-control-plane.sh preview --branch feat/x
[[ $status -ne 0 ]] && grep -q "not 401" "$scratch/out"
expect "a deployed API that answers a session-less request with 200 fails the deploy" $?

# ---- deploy: production ---------------------------------------------------------------------
reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
run deploy-control-plane.sh production
[[ $status -eq 0 ]]
expect "production deploys" $?
secrets_line=$(grep "secrets set" "$CALLS")
for name in DATABASE_URL HEPH_MIGRATION_DATABASE_URL HEPH_API_SECRET_KEY_BASE HEPH_API_GITHUB_CLIENT_ID \
  HEPH_API_GITHUB_CLIENT_SECRET HEPH_WEBHOOK_SECRET GH_TOKEN HEPH_API_ALLOWED_LOGINS HEPH_REPOSITORIES; do
  [[ $secrets_line == *" ${name}="* ]]
  expect "production sets ${name}" $?
done
grep -q "^curl GET .*/projects/proj-prod/branches" "$CALLS" && ! grep -q "^curl POST" "$CALLS"
expect "production reads the default branch of the production project and makes none" $?
grep -q "^fly deploy --config control-plane/fly.toml --app hephaestium-control-plane --ha=false --yes --env HEPH_API_BASE_URL=https://hephaestium-control-plane.fly.dev" "$CALLS"
expect "production deploys the one file" $?

# The control plane acts as its own App: with the App's id and key, no personal token is needed
# and none is set; with neither, the token is still required.
reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
CONTROL_PLANE_GH_TOKEN="" HEPH_APP_ID=77 HEPH_APP_KEY="-----BEGIN KEY-----
PLANTEDAPPKEYBODY
-----END KEY-----" run deploy-control-plane.sh production
grep -q '^deployed ' "$scratch/out"
expect "production deploys as the App with no personal token" $?
secrets_line=$(tr '\n' ' ' <"$CALLS")
[[ $secrets_line == *" HEPH_APP_ID=77 "* || $secrets_line == *" HEPH_APP_ID=77" ]] && [[ $secrets_line == *" HEPH_APP_KEY="* ]]
expect "production passes the App's id and key" $?
[[ $secrets_line != *" GH_TOKEN="* ]]
expect "production sets no personal token when it acts as the App" $?
! grep -q "PLANTEDAPPKEYBODY" "$scratch/out"
expect "the App's key is never printed" $?

reset
CONTROL_PLANE_GH_TOKEN="" run deploy-control-plane.sh production
[[ $status -ne 0 ]] && grep -q "CONTROL_PLANE_GH_TOKEN" "$scratch/out"
expect "production with neither the App nor a token is refused, naming the token" $?

reset
HEPH_APP_ID=77 HEPH_APP_KEY="" run deploy-control-plane.sh production
[[ $status -ne 0 ]] && grep -q "HEPH_APP_KEY" "$scratch/out"
expect "the App's id without its key is refused" $?

# The settings that are passed only when set: every secret and variable row of deploy/settings.txt
# that the deploy does not take as a requirement, each given a value its kind accepts.
# shellcheck source=lib/settings.sh
source "$here/lib/settings.sh"
read_settings "$here/../deploy/settings.txt"

# The repository shape every `repository` and `repos` setting is held to is the one in
# cases/repository/, which the Rust, Elixir and TypeScript parsers are tested against too.
# repository_cases <file>: the lines of a shared case file, comments and empty lines skipped, the
# rest read exactly as they stand.
repository_cases() {
  local line
  while IFS= read -r line || [[ -n $line ]]; do
    [[ -z $line || $line == '#'* ]] || printf '%s\n' "$line"
  done <"$here/../cases/repository/$1"
}
accepted_all=0 refused_all=0 accepted_count=0 refused_count=0
while IFS= read -r line; do
  accepted_count=$((accepted_count + 1))
  valid_repository "$line" || accepted_all=1
done < <(repository_cases accepted.txt)
while IFS= read -r line; do
  refused_count=$((refused_count + 1))
  ! valid_repository "$line" || { refused_all=1; echo "taken: ${line}" >&2; }
done < <(repository_cases rejected.txt)
[[ $accepted_count -gt 10 && $accepted_all -eq 0 ]]
expect "every string in cases/repository/accepted.txt is a repository to the deploy" $?
[[ $refused_count -gt 10 && $refused_all -eq 0 ]] && ! valid_repository ""
expect "every string in cases/repository/rejected.txt, and the empty one, is refused by the deploy" $?

# sample_for <kind>: a value the kind accepts.
sample_for() {
  case $1 in
    int:*) local low=${1#int:}; echo "${low%%-*}" ;;
    multiplier) echo 2 ;;
    share) echo 0.7 ;;
    enum:* | flag:*) local list=${1#*:}; echo "${list%%/*}" ;;
    url) echo https://collector.example:4318 ;;
    hosts) echo docs.rs ;;
    kv) echo delivery=0.9,window_days=14 ;;
    observe) echo a/b=statements ;;
    repositories | repository | repos | repo) echo a/b ;;
    *) echo v1 ;;
  esac
}
# A value one step outside what the kind accepts, or nothing where any text is accepted.
bad_for() {
  case $1 in
    int:*) echo '-1' ;;
    multiplier) echo 0 ;;
    share) echo 1.5 ;;
    enum:* | flag:*) echo maybe ;;
    url) echo ftp://collector.example ;;
    hosts) echo https://docs.rs/page ;;
    kv) echo delivery ;;
    observe) echo a/b ;;
    repositories | repository) echo not-a-repository ;;
    *) echo "" ;;
  esac
}
# Rows the deploy takes as requirements or in pairs, so the pass-through below leaves them be.
handled=" HEPH_API_SECRET_KEY_BASE HEPH_API_GITHUB_CLIENT_ID HEPH_API_GITHUB_CLIENT_SECRET HEPH_WEBHOOK_SECRET HEPH_API_ALLOWED_LOGINS HEPH_REPOSITORIES HEPH_APP_ID HEPH_APP_KEY HEPH_REVIEW_APP_ID HEPH_REVIEW_APP_KEY "
optional=()
for i in "${!SETTING_NAME[@]}"; do
  case ${SETTING_CLASS[$i]} in secret | variable) ;; *) continue ;; esac
  [[ $handled == *" ${SETTING_NAME[$i]} "* ]] || optional+=("$i")
done
((${#optional[@]} > 20))
expect "deploy/settings.txt names the optional settings the deploy passes (${#optional[@]})" $?

reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
(
  export HEPH_REPOSITORIES="a/b, c/d" HEPH_REVIEW_APP_ID=42
  # Each setting is exported inside its own subshell so it cannot leak into the next case.
  for i in "${optional[@]}"; do
    export "${SETTING_NAME[$i]}=$(sample_for "${SETTING_KIND[$i]}")"
  done
  export HEPH_REVIEW_APP_KEY="-----BEGIN KEY-----
PLANTEDKEYBODY
-----END KEY-----"
  run deploy-control-plane.sh production
)
grep -q '^deployed ' "$scratch/out"
expect "production deploys with every optional setting" $?
secrets_line=$(tr '\n' ' ' <"$CALLS")
for i in "${optional[@]}"; do
  pair="${SETTING_NAME[$i]}=$(sample_for "${SETTING_KIND[$i]}")"
  [[ $secrets_line == *" ${pair} "* || $secrets_line == *" ${pair}" ]]
  expect "production passes ${SETTING_NAME[$i]} when set" $?
done
[[ $secrets_line == *" HEPH_REVIEW_APP_ID=42 "* ]]
expect "production passes the review App's id when set" $?
[[ $secrets_line == *" HEPH_REVIEW_APP_KEY="* ]]
expect "production passes the review key when set" $?
! grep -q "PLANTEDKEYBODY" "$scratch/out"
expect "the review key is never printed" $?
grep -q "^    secrets set: .*HEPH_REVIEW_APP_KEY" "$scratch/out"
expect "the summary line names the review key without its value" $?

reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
run deploy-control-plane.sh production
secrets_line=$(grep "secrets set" "$CALLS")
for i in "${optional[@]}"; do
  [[ $secrets_line != *"${SETTING_NAME[$i]}="* ]]
  expect "production leaves ${SETTING_NAME[$i]} out when not set" $?
done
for name in HEPH_REVIEW_APP_ID HEPH_REVIEW_APP_KEY; do
  [[ $secrets_line != *"${name}="* ]]
  expect "production leaves ${name} out when not set" $?
done

# A setting that names repositories may name only ones HEPH_REPOSITORIES takes in; every row of
# that kind is tried.
for i in "${!SETTING_NAME[@]}"; do
  case ${SETTING_KIND[$i]} in repos | repo | observe) ;; *) continue ;; esac
  name=${SETTING_NAME[$i]}
  value="o/r,x/y"
  [[ ${SETTING_KIND[$i]} == observe ]] && value="o/r=statements+logs, x/y=page"
  [[ ${SETTING_KIND[$i]} == repo ]] && value="x/y"
  reset
  echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
  (
    export "${name}=${value}"
    run deploy-control-plane.sh production
  )
  ! grep -q '^deployed ' "$scratch/out" && grep -q "${name} names x/y" "$scratch/out" && ! grep -q "secrets set" "$CALLS"
  expect "${name} naming a repository outside HEPH_REPOSITORIES stops the deploy before anything is set" $?
done

# A value its kind does not accept fails before Fly is asked anything, naming the variable.
for i in "${!SETTING_NAME[@]}"; do
  case ${SETTING_CLASS[$i]} in secret | variable) ;; *) continue ;; esac
  name=${SETTING_NAME[$i]}
  bad=$(bad_for "${SETTING_KIND[$i]}")
  [[ -n $bad ]] || continue
  # A list of repositories is checked for its shape in HEPH_REPOSITORIES, the only one of its kind.
  reset
  echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
  (
    export "${name}=${bad}"
    run deploy-control-plane.sh production
  )
  ! grep -q '^deployed ' "$scratch/out" && grep -q "^FAIL deploy: ${name} " "$scratch/out" && ! grep -q . "$CALLS"
  expect "${name} given a value its kind (${SETTING_KIND[$i]}) refuses stops the deploy before Fly is asked anything" $?
done

# A repository in a setting is held to the same shape wherever it is named, so a value the shared
# cases refuse stops the deploy, naming the variable.
for pair in HEPH_SLO_NOTICE_REPOSITORY=a/b/c HEPH_SLO_NOTICE_REPOSITORY=-a/b HEPH_REPOSITORIES=a/b,a_b/c HEPH_OBSERVE=a_b/c=statements HEPH_OBSERVE=a/b=x=y; do
  reset
  echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
  (
    export "${pair%%=*}=${pair#*=}"
    run deploy-control-plane.sh production
  )
  grep -q "^FAIL deploy: ${pair%%=*} " "$scratch/out" && ! grep -q . "$CALLS"
  expect "${pair} is refused before Fly is asked anything" $?
done

# The ends of a range.
for pair in HEPH_WORKLOAD_TIMEOUT=59 HEPH_WORKLOAD_TIMEOUT=14401 HEPH_PROVEN_SLOTS=0 HEPH_PROVEN_SLOTS=65 HEPH_REVISIONS=abc HEPH_CALIBRATION_MIN_SAMPLE=0; do
  reset
  echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
  (
    export "${pair%%=*}=${pair#*=}"
    run deploy-control-plane.sh production
  )
  grep -q "^FAIL deploy: ${pair%%=*} " "$scratch/out" && ! grep -q . "$CALLS"
  expect "${pair} is refused before Fly is asked anything" $?
done
for pair in HEPH_WORKLOAD_TIMEOUT=60 HEPH_WORKLOAD_TIMEOUT=14400 HEPH_PROVEN_SLOTS=64 HEPH_REVISIONS=0; do
  reset
  echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
  (
    export "${pair%%=*}=${pair#*=}"
    run deploy-control-plane.sh production
  )
  grep -q '^deployed ' "$scratch/out"
  expect "${pair} is accepted" $?
done

# A ticket is closed on a verdict, so a repository whose tickets are closed is one whose merged
# tickets are judged.
reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
(
  export HEPH_REPOSITORIES="a/b, c/d" HEPH_CLOSURES="a/b,c/d" HEPH_COMPLETENESS="a/b"
  run deploy-control-plane.sh production
)
grep -q "HEPH_CLOSURES names c/d, not in HEPH_COMPLETENESS" "$scratch/out" && ! grep -q . "$CALLS"
expect "a repository in HEPH_CLOSURES and not in HEPH_COMPLETENESS stops the deploy before Fly is asked anything" $?
reset
echo hephaestium-control-plane >>"$FIXTURES/apps-existing"
(
  export HEPH_REPOSITORIES="a/b, c/d" HEPH_CLOSURES="a/b" HEPH_COMPLETENESS="c/d, a/b"
  run deploy-control-plane.sh production
)
grep -q '^deployed ' "$scratch/out"
expect "a repository in both HEPH_CLOSURES and HEPH_COMPLETENESS is accepted" $?

# ---- cleanup --------------------------------------------------------------------------------
reset
echo '{"branches":[{"id":"br-parent","name":"production"},{"id":"br-p","name":"preview/feat-x"}]}' >"$FIXTURES/branches.json"
echo heph-cp-pr-feat-x >>"$FIXTURES/apps-existing"
run cleanup-preview.sh --branch feat/x
[[ $status -eq 0 ]]
expect "cleanup succeeds" $?
destroy_line=$(grep -n "fly apps destroy heph-cp-pr-feat-x --yes" "$CALLS" | cut -d: -f1)
delete_line=$(grep -n "curl DELETE .*/branches/br-p$" "$CALLS" | cut -d: -f1)
[[ -n $destroy_line && -n $delete_line && $destroy_line -lt $delete_line ]]
expect "the Fly app is destroyed before the Neon branch is deleted" $?
! grep DELETE "$CALLS" | grep -q "br-parent"
expect "the parent branch is not touched" $?

reset
run cleanup-preview.sh --branch feat/x
[[ $status -eq 0 ]] && grep -q "already gone" "$scratch/out"
expect "cleanup of what is already gone succeeds and says so" $?

reset
(
  unset NEON_STAGING_API_KEY
  run cleanup-preview.sh --branch feat/x
  [[ $status -ne 0 ]] && ! grep -q "destroy" "$CALLS"
)
expect "cleanup with a missing secret fails and destroys nothing" $?

(PATH="/usr/bin:/bin" "$here/cleanup-preview.sh" --branch feat/x >"$scratch/out" 2>&1) && r=0 || r=1
expect "cleanup with no fly on the path fails rather than skips" $((r == 1 ? 0 : 1))

# ---- sweep ----------------------------------------------------------------------------------
old=2020-01-01T00:00:00Z
young=$(date -u -v-1H +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d '1 hour ago' +%Y-%m-%dT%H:%M:%SZ)
reset
printf 'feat-open\nfeat-stale\n' >"$FIXTURES/open-prs.txt"
echo '[{"Name":"hephaestium-control-plane"},{"Name":"heph-cp-pr-feat-open"},{"Name":"heph-cp-pr-feat-stale"},{"Name":"heph-cp-pr-gone"},{"Name":"heph-cp-pr-fresh"}]' >"$FIXTURES/apps-list.json"
# An open pull request's preview is as old as its last push, which is when its Neon branch was
# made; its machine can be older, so the machine's age must not decide.
echo "[{\"created_at\":\"$old\"}]" >"$FIXTURES/machines-heph-cp-pr-feat-open.json"
echo "[{\"created_at\":\"$old\"}]" >"$FIXTURES/machines-heph-cp-pr-feat-stale.json"
echo "[{\"created_at\":\"$old\"}]" >"$FIXTURES/machines-heph-cp-pr-gone.json"
echo "[{\"created_at\":\"$young\"}]" >"$FIXTURES/machines-heph-cp-pr-fresh.json"
echo "{\"branches\":[{\"id\":\"br-parent\",\"name\":\"production\",\"created_at\":\"$old\"},{\"id\":\"br-o\",\"name\":\"preview/feat-open\",\"created_at\":\"$young\"},{\"id\":\"br-s\",\"name\":\"preview/feat-stale\",\"created_at\":\"$old\"},{\"id\":\"br-g\",\"name\":\"preview/gone\",\"created_at\":\"$old\"},{\"id\":\"br-f\",\"name\":\"preview/fresh\",\"created_at\":\"$young\"}]}" >"$FIXTURES/branches.json"
run sweep-preview-orphans.sh --dry-run
[[ $status -eq 0 ]] && grep -q "WOULD DESTROY heph-cp-pr-gone" "$scratch/out" && ! grep -q "apps destroy" "$CALLS" && ! grep -q "DELETE" "$CALLS"
expect "a dry run says what would go and destroys nothing" $?
run sweep-preview-orphans.sh
grep -q "fly apps destroy heph-cp-pr-gone --yes" "$CALLS" && grep -q "DELETE .*/branches/br-g" "$CALLS"
expect "an app and a branch no open pull request owns are destroyed" $?
grep -q "fly apps destroy heph-cp-pr-feat-stale --yes" "$CALLS" && grep -q "DELETE .*/branches/br-s" "$CALLS"
expect "a preview of an open pull request with no push past the limit is removed" $?
! grep -q "destroy heph-cp-pr-feat-open\|destroy heph-cp-pr-fresh\|destroy hephaestium-control-plane" "$CALLS" &&
  ! grep -q "DELETE .*/branches/br-o\|DELETE .*/branches/br-f\|DELETE .*/branches/br-parent" "$CALLS"
expect "a preview of an open pull request pushed to within the limit is kept, as are a young one's, production's and the parent are kept" $?

reset
echo "[]" >"$FIXTURES/apps-list.json"
: >"$FIXTURES/open-prs.txt"
run sweep-preview-orphans.sh
[[ $status -ne 0 ]] && grep -q "empty or unreadable" "$scratch/out"
expect "a sweep over an empty listing fails instead of reporting a clean pass" $?

if ((failures)); then
  echo "${failures} failed" >&2
  exit 1
fi
echo "all passed"
