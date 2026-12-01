#!/usr/bin/env bash
# A Postgres server from the flake's own programs, for a CI job's tests: the same major version
# production runs, where a service container's tag would be a second place to write it.
#
#   ci-postgres.sh start <data directory> [port]
#   ci-postgres.sh stop <data directory>
#
# The server listens on this machine only, with the user and password `postgres` that the jobs'
# connection strings name. In a GitHub job, `start` also puts the programs on the path.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

die() {
  echo "FAIL ci-postgres: $*" >&2
  exit 1
}

bin=${CI_POSTGRES_BIN:-$(nix build --no-link --print-out-paths "$root#postgres^out")/bin}

action=${1:-}
data=${2:-}
[[ -n $data ]] || die "usage: ci-postgres.sh start|stop <data directory> [port]"

case $action in
  start)
    port=${3:-5432}
    password=$(mktemp)
    echo postgres >"$password"
    "$bin/initdb" -D "$data" -U postgres --auth=scram-sha-256 --pwfile="$password" -E UTF8 \
      --locale-provider=builtin --locale=C.UTF-8 >/dev/null
    rm -f "$password"
    "$bin/pg_ctl" -D "$data" -l "$data.log" -w -t 60 \
      -o "-p $port -c listen_addresses=localhost -c unix_socket_directories=''" start >/dev/null ||
      die "the server did not start: $(tail -5 "$data.log")"
    "$bin/postgres" --version
    if [[ -n ${GITHUB_PATH:-} ]]; then
      echo "$bin" >>"$GITHUB_PATH"
    fi
    ;;
  stop)
    "$bin/pg_ctl" -D "$data" -m fast -w -t 60 stop >/dev/null
    ;;
  *) die "usage: ci-postgres.sh start|stop <data directory> [port]" ;;
esac
