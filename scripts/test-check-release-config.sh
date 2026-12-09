#!/usr/bin/env bash
# The release-config check, against stand-ins for a release's command that behave as a good and as
# several faulty releases would. The stand-ins are synthetic: this shows the check passes and
# fails as intended, not that a real release evaluates its config; the check run on the built
# image does that.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
check="$PWD/scripts/check-release-config.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

fail() { echo "FAIL: $1" >&2; exit 1; }

# A release whose config reads HEPH_SLO_NOTICE_REPOSITORY as the real one does: a value that is
# not owner/name stops the boot with an error naming the setting, and a valid one is kept. FAULT
# picks a way for it to be wrong.
cat >"$scratch/release" <<'RELEASE'
#!/usr/bin/env bash
value="${HEPH_SLO_NOTICE_REPOSITORY:-}"
named="HEPH_SLO_NOTICE_REPOSITORY must be one repository as owner/name"
case "${FAULT:-}:$value" in
  undefined:?*)
    echo "** (UndefinedFunctionError) function ControlPlane.Repository.valid?/1 is undefined" >&2
    exit 1 ;;
  accepts-all:?*) ;;
  silent:*[!a-z/]* | silent:a) exit 1 ;;
  :*[!A-Za-z0-9/]* | :a)
    echo "** (RuntimeError) $named, not \"$value\"" >&2
    exit 1 ;;
esac
if [ -n "$value" ]; then echo "[notice_repository: \"$value\"]"; else echo "nil"; fi
RELEASE
chmod +x "$scratch/release"

run() { # fault -> sets code and said
  set +e
  said=$(FAULT="$1" "$check" "$scratch/release" 2>&1)
  code=$?
  set -e
}

run ""
[ "$code" = 0 ] || fail "a release that evaluates its config as intended should pass, got $code: $said"

run undefined
[ "$code" != 0 ] || fail "a release whose config calls code that is not there should fail"
case "$said" in *UndefinedFunctionError*) ;; *) fail "the crash is not shown: $said" ;; esac

run accepts-all
[ "$code" != 0 ] || fail "a release that accepts a value that is not owner/name should fail"
case "$said" in *"accepted"*) ;; *) fail "the fault is not said: $said" ;; esac

run silent
[ "$code" != 0 ] || fail "a release that refuses without naming the setting should fail"
case "$said" in *"does not name"*) ;; *) fail "the missing name is not said: $said" ;; esac

set +e
said=$("$check" 2>&1)
code=$?
set -e
[ "$code" = 2 ] || fail "no command should be a usage error, got $code"

echo "ok"
