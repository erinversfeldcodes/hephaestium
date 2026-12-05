#!/usr/bin/env bash
# Whether the control plane can be reached and its database answers, asked from outside it.
#
# The control plane cannot say that it is down, so this is run by something that is not the
# control plane: .github/workflows/probe.yml every fifteen minutes, or a person's terminal. It
# asks the public health route, which is 200 while the database answers and 503, with the reason,
# while it does not, and exits non-zero with the reason on anything else, so a platform's own
# check, a probe's own failure and a refusal for the database's quota are all told apart by the
# line it prints.
#
# usage: check-control-plane.sh <base url, with no trailing slash>
set -euo pipefail

base="${1:-}"
case "$base" in
  https://*) ;;
  *)
    echo "usage: check-control-plane.sh https://<host>" >&2
    exit 2
    ;;
esac

body=$(mktemp)
trap 'rm -f "$body"' EXIT

# Three tries, ten seconds apart, so a deploy replacing the machine or one dropped packet is not
# an incident. Each try gives up after twenty seconds.
attempts=3
for attempt in $(seq 1 "$attempts"); do
  status=$(curl --silent --show-error --max-time 20 --output "$body" --write-out '%{http_code}' \
    "$base/api/health" 2>"$body.err" || true)
  if [ "$status" = "200" ] && grep -q '"status":"ok"' "$body"; then
    echo "the control plane at $base answers and its database answers"
    rm -f "$body.err"
    exit 0
  fi
  if [ "$attempt" -lt "$attempts" ]; then
    sleep "${PROBE_RETRY_SECONDS:-10}"
  fi
done

if [ "$status" = "000" ] || [ -z "$status" ]; then
  echo "the control plane at $base could not be reached: $(tr '\n' ' ' <"$body.err")" >&2
elif [ "$status" = "503" ]; then
  echo "the control plane at $base is up and says its database is not: $(tr '\n' ' ' <"$body")" >&2
else
  echo "the control plane at $base answered $status to its health route: $(head -c 200 "$body")" >&2
fi
rm -f "$body.err"
exit 1
