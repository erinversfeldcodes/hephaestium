#!/usr/bin/env bash
# The limited network a run's container is on: a Docker network that is internal, so that nothing
# on it reaches anything beyond it, and a proxy on it and on an ordinary network that allows the
# hosts in docs/container-allowlist.txt and refuses the rest.
#
#   scripts/container-network.sh up        make the networks and start the proxy
#   scripts/container-network.sh down      stop the proxy and remove the networks
#   scripts/container-network.sh print     say what `up` would run, and run nothing
#
# Then run with:
#   executor ... --container IMAGE --container-network heph-run --container-proxy http://heph-proxy:3128
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

internal=${HEPH_CONTAINER_NETWORK:-heph-run}
outside=${HEPH_CONTAINER_EGRESS_NETWORK:-heph-egress}
proxy=${HEPH_CONTAINER_PROXY_NAME:-heph-proxy}
image=${HEPH_CONTAINER_PROXY_IMAGE:-ubuntu/squid:6.6-24.04_beta}
allowed=$PWD/docs/container-allowlist.txt

# The proxy's rules: a client may ask for a host on the list, over https by CONNECT or plain, and
# nothing else is answered.
config=$(mktemp)
# The temporary file only: `up` points $config at a kept copy, which the proxy reads for as long as
# it runs and which this must not delete.
temporary=$config
trap 'rm -f "$temporary"' EXIT
cat >"$config" <<'SQUID'
http_port 3128
acl allowed dstdomain "/etc/squid/allowed.txt"
acl ssl_ports port 443
acl connect method CONNECT
http_access deny connect !ssl_ports
http_access allow allowed
http_access deny all
cache deny all
SQUID

# What `up` runs, said once: `docker` runs each, or `print` says each.
bring_up() {
  exists "$internal" || run network create --internal "$internal"
  exists "$outside" || run network create "$outside"
  run rm -f "$proxy"
  run run -d --name "$proxy" --restart unless-stopped --network "$outside" \
    -v "$allowed:/etc/squid/allowed.txt:ro" -v "$config:/etc/squid/squid.conf:ro" "$image"
  run network connect "$internal" "$proxy"
}

case ${1:-} in
  print)
    exists() { return 1; }
    run() { printf 'docker'; printf ' %q' "$@"; echo; }
    bring_up
    ;;
  up)
    # The configuration is kept where the proxy can read it for as long as it runs.
    install -d "$HOME/.config/hephaestium"
    cp "$config" "$HOME/.config/hephaestium/proxy-squid.conf"
    config=$HOME/.config/hephaestium/proxy-squid.conf
    exists() { docker network inspect "$1" >/dev/null 2>&1; }
    # A proxy of an earlier start is replaced, and one that is not there is not an error.
    run() { if [ "$1" = rm ]; then docker "$@" >/dev/null 2>&1 || true; else docker "$@" >/dev/null; fi; }
    bring_up
    echo "the proxy is http://$proxy:3128, on the network $internal"
    ;;
  down)
    docker rm -f "$proxy" >/dev/null 2>&1 || true
    docker network rm "$internal" "$outside" >/dev/null 2>&1 || true
    ;;
  *)
    echo "usage: $0 up|down|print" >&2
    exit 2
    ;;
esac
