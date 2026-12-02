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
trap 'rm -f "$config"' EXIT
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

commands() {
  cat <<COMMANDS
docker network create --internal $internal
docker network create $outside
docker run -d --name $proxy --restart unless-stopped --network $outside -v $allowed:/etc/squid/allowed.txt:ro -v $config:/etc/squid/squid.conf:ro $image
docker network connect $internal $proxy
COMMANDS
}

case ${1:-} in
  print)
    commands
    ;;
  up)
    # The configuration is kept where the proxy can read it for as long as it runs.
    install -d "$HOME/.config/hephaestium"
    cp "$config" "$HOME/.config/hephaestium/proxy-squid.conf"
    config=$HOME/.config/hephaestium/proxy-squid.conf
    docker network inspect "$internal" >/dev/null 2>&1 || docker network create --internal "$internal" >/dev/null
    docker network inspect "$outside" >/dev/null 2>&1 || docker network create "$outside" >/dev/null
    docker rm -f "$proxy" >/dev/null 2>&1 || true
    docker run -d --name "$proxy" --restart unless-stopped --network "$outside" \
      -v "$allowed:/etc/squid/allowed.txt:ro" -v "$config:/etc/squid/squid.conf:ro" "$image" >/dev/null
    docker network connect "$internal" "$proxy"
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
