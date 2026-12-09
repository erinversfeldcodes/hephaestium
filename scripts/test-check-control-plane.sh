#!/usr/bin/env bash
# The probe of the control plane, against a stand-in for curl that answers as a chosen server
# would: what the probe passes and fails, and what it says. The stand-in is synthetic, so this
# shows the probe reads the answers as intended, not that the real service answers as they do.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
probe="$PWD/scripts/check-control-plane.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
mkdir "$scratch/bin"

# A curl that writes FAKE_BODY to the file after --output and prints FAKE_STATUS, or fails as curl
# does when nothing answers (FAKE_STATUS=000), counting its calls.
cat >"$scratch/bin/curl" <<'CURL'
#!/usr/bin/env bash
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then out="$2"; shift; fi
  shift
done
echo x >>"$FAKE_CALLS"
printf '%s' "$FAKE_BODY" >"$out"
if [ "$FAKE_STATUS" = "000" ]; then
  echo "curl: (7) Failed to connect" >&2
  exit 7
fi
printf '%s' "$FAKE_STATUS"
CURL
chmod +x "$scratch/bin/curl"

fail() { echo "FAIL: $1" >&2; exit 1; }

run() { # status body -> sets code and said
  : >"$scratch/calls"
  set +e
  said=$(PATH="$scratch/bin:$PATH" PROBE_RETRY_SECONDS=0 FAKE_STATUS="$1" FAKE_BODY="$2" \
    FAKE_CALLS="$scratch/calls" "$probe" https://cp.example 2>&1)
  code=$?
  set -e
}

run 200 '{"status":"ok"}'
[ "$code" = 0 ] || fail "a healthy answer should pass, got $code: $said"

run 503 '{"status":"unavailable","reason":"the database refused: its account or project is over its quota"}'
[ "$code" = 1 ] || fail "a 503 should fail, got $code"
case "$said" in *"over its quota"*) ;; *) fail "the reason is not said: $said" ;; esac
[ "$(wc -l <"$scratch/calls")" -eq 3 ] || fail "a failure should be tried three times"

run 000 ''
[ "$code" = 1 ] || fail "no answer should fail, got $code"
case "$said" in *"could not be reached"*) ;; *) fail "unreachable is not said: $said" ;; esac

run 200 '<html>not the health route</html>'
[ "$code" = 1 ] || fail "a 200 that is not the health answer should fail, got $code"

run 404 'not found'
[ "$code" = 1 ] || fail "a 404 should fail, got $code"

set +e
"$probe" http://insecure.example >/dev/null 2>&1
[ $? = 2 ] || fail "a plain http address should be refused"
set -e

echo "the probe passes a healthy answer and fails an unreachable, unhealthy or wrong one, saying which"
