#!/bin/sh
# A stand-in `docker` for tests: it logs each call, keeps the containers and networks a test
# starts as files under STATE, and runs a foreground command where it stands, as the container
# would. A detached container is only recorded: what it would run is not run here.
#   STATE/calls.log             one call per line, words joined by the unit separator
#   STATE/labels/<image>        what `image inspect` prints (/ and : in the name made _)
#   STATE/postgres-images/<i>   present when the image holds PostgreSQL
#   STATE/tools                 what the image prints when asked which tools it has
#   STATE/unreachable          present when a database is not reachable from any network; holding
#                               the word exited, the database's container has also ended
#   STATE/networks/<name>       the network's flags: internal or open, then its labels
#   STATE/containers/<name>     the container's networks, then its labels
state="@STATE@"
mkdir -p "$state/containers" "$state/networks" "$state/labels" "$state/postgres-images"
printf '%s\037' "$@" >> "$state/calls.log"
printf '\n' >> "$state/calls.log"
file_of() { printf '%s' "$1" | tr '/:' '__'; }
case "$1" in
image)
  for last; do :; done
  f="$state/labels/$(file_of "$last")"
  [ -f "$f" ] && cat "$f"
  exit 0;;
network)
  case "$2" in
  create)
    shift 2
    kind=open; labels=""
    while [ $# -gt 1 ]; do
      case "$1" in
      --internal) kind=internal; shift;;
      --label) labels="$labels $2"; shift 2;;
      --driver) shift 2;;
      *) shift;;
      esac
    done
    printf '%s\n%s\n' "$kind" "$labels" > "$state/networks/$1"
    echo "$1"; exit 0;;
  rm) shift 2; for n; do rm -f "$state/networks/$n"; done; exit 0;;
  ls)
    for f in "$state"/networks/*; do
      [ -f "$f" ] || continue
      for want; do case "$want" in label=*) grep -q -- "${want#label=}" "$f" || continue 2;; esac; done
      basename "$f"
    done
    exit 0;;
  esac
  exit 0;;
rm)
  shift
  for n; do case "$n" in -*) ;; *) rm -f "$state/containers/$n";; esac; done
  exit 0;;
ps)
  for f in "$state"/containers/*; do
    [ -f "$f" ] || continue
    for want; do case "$want" in label=*) grep -q -- "${want#label=}" "$f" || continue 2;; esac; done
    basename "$f"
  done
  exit 0;;
logs) exit 0;;
inspect)
  # A database that is unreachable because its container ended says so; one that is merely not
  # answering is still running.
  if [ -f "$state/unreachable" ] && [ "$(cat "$state/unreachable")" = exited ]; then echo exited; else echo running; fi
  exit 0;;
run) ;;
*) exit 0;;
esac
shift
dir=.; detached=no; name=""; nets=""; labels=""; image=""
while [ $# -gt 0 ]; do
  case "$1" in
  -d|--detach) detached=yes; shift;;
  --workdir) dir="$2"; shift 2;;
  --name) name="$2"; shift 2;;
  --network) nets="$nets $2"; shift 2;;
  --label) labels="$labels $2"; shift 2;;
  @IMAGES@) image="$1"; shift; break;;
  --*=*|--rm|--init|--interactive|-i) shift;;
  -e) shift 2;;
  --*) shift 2;;
  *) shift;;
  esac
done
if [ "$detached" = yes ]; then
  printf '%s\n%s\n' "$nets" "$labels" > "$state/containers/$name"
  echo "stand-in-$name"; exit 0
fi
case "$*" in
*HEPH_DB_URL*)
  # What a container on `nets` can reach: a database on a network it is on, unless the test
  # said nothing is reachable. The address is read from the variable the command was given.
  host="${HEPH_DB_URL#*@}"; host="${host%%:*}"
  [ -f "$state/unreachable" ] && { echo "could not translate host name" >&2; exit 2; }
  [ -f "$state/containers/$host" ] || { echo "could not translate host name \"$host\"" >&2; exit 2; }
  net="$(head -n 1 "$state/containers/$host" | tr -d ' ')"
  case " $nets " in *" $net "*) echo 1; exit 0;; esac
  echo "connection refused" >&2; exit 2;;
*heph-tools-probe*)
  # The image's answer to which of a list of tools it has: what a test put in STATE/tools.
  cat "$state/tools" 2>/dev/null; exit 0;;
*/usr/local/bin/heph-hook*)
  # The image's command check, which a contained agent run asks for before it starts.
  echo "heph-hook @HOOK_VERSION@"; exit 0;;
*usr/lib/postgresql*)
  [ -f "$state/postgres-images/$(file_of "$image")" ] && exit 0
  echo "no such file" >&2; exit 2;;
esac
cd "$dir" && exec "$@"
