#!/usr/bin/env bash
# Conventional-commit release helper. The repository has one version, taken
# from the commits on the default branch since the last v<version> tag.
#
#   release.sh version   print the next version, or nothing if no commit
#                        since the last release warrants one
#   release.sh notes     print release notes for those commits
#   release.sh lint      check the commit subjects read on stdin
#   release.sh attribution
#                        fail if the text on stdin credits an agent
#   release.sh check-version BINARY VERSION
#                        fail unless BINARY --version reports VERSION
#   release.sh gate-check [--report FILE] TAG TARGET
#                        fail unless the evaluation gate passed for the commit TARGET, or a
#                        person recorded an override for TAG. The report is FILE, else the
#                        GATE_REPORT variable, else evals/gate-report.json: the release workflow's
#                        gate job writes one of its own, and the job that publishes names it
#   release.sh would-release MESSAGE...
#                        exit 0 when any commit message would bump the version (feat, fix, perf or
#                        a breaking change), 1 when none would
#   release.sh stored-report DIGEST [--results]
#                        (with --results, print the replay's results stored beside it) print the gate report stored for the shipped content DIGEST (the
#                        gate-reports branch) when it passed and fits this repository's
#                        thresholds and corpus; otherwise fail, saying why
#   release.sh is-tip TARGET TIP
#                        fail unless TARGET is TIP, the commit main points at now: only the latest
#                        main is released
#   release.sh shipped-digest COMMIT
#                        print the digest of what a release ships at COMMIT, the content the gate
#                        report rests on, which a squash merge does not change
#   release.sh gate-notes [--report FILE] TAG TARGET
#                        print the release notes' section on the gate: how it passed, or who
#                        overrode it and why
#
# A breaking change (`type!:` or a BREAKING CHANGE footer) bumps the major
# version, feat the minor, fix and perf the patch. Other types (docs, test,
# ci, ...) are recorded in the notes of the next release but do not cause one.
#
# The version is derived, never written down: there is no version file to
# keep in step with the tags, so the two cannot disagree.
set -euo pipefail

TYPES="feat|fix|perf|refactor|docs|test|build|ci|chore|style|revert"
SUBJECT_RE="^($TYPES)(\([a-z0-9-]+\))?(!)?: .+"
BREAKING_RE="^[a-z]+(\([a-z0-9-]+\))?!: "
FEAT_RE="^feat(\([a-z0-9-]+\))?: "
FIX_RE="^(fix|perf)(\([a-z0-9-]+\))?: "

last_tag() {
  git tag --list 'v[0-9]*' --sort=-v:refname | head -n1
}

# Commit messages since the last tag, NUL-separated.
messages() {
  local tag
  tag=$(last_tag)
  git log -z --no-merges --format=%B "${tag:+$tag..}HEAD"
}

# 3 major, 2 minor, 1 patch, 0 no release.
bump_of() {
  local subject=${1%%$'\n'*}
  if [[ $subject =~ $BREAKING_RE ]] || grep -qE '^BREAKING[ -]CHANGE: ' <<<"$1"; then
    echo 3
  elif [[ $subject =~ $FEAT_RE ]]; then
    echo 2
  elif [[ $subject =~ $FIX_RE ]]; then
    echo 1
  else
    echo 0
  fi
}

version() {
  local bump=0 b msg tag current major minor patch
  while IFS= read -r -d '' msg; do
    b=$(bump_of "$msg")
    if ((b > bump)); then bump=$b; fi
  done < <(messages)
  ((bump > 0)) || return 0

  tag=$(last_tag)
  current=${tag#v}
  IFS=. read -r major minor patch <<<"${current:-0.0.0}"
  case $bump in
    3) echo "$((major + 1)).0.0" ;;
    2) echo "$major.$((minor + 1)).0" ;;
    1) echo "$major.$minor.$((patch + 1))" ;;
  esac
}

section() {
  local title=$1
  shift
  (($# > 0)) || return 0
  printf '## %s\n\n' "$title"
  printf -- '- %s\n' "$@"
  printf '\n'
}

notes() {
  local msg subject
  local -a breaking=() features=() fixes=() other=()
  while IFS= read -r -d '' msg; do
    subject=${msg%%$'\n'*}
    case $(bump_of "$msg") in
      3) breaking+=("$subject") ;;
      2) features+=("$subject") ;;
      1) fixes+=("$subject") ;;
      *) other+=("$subject") ;;
    esac
  done < <(messages)

  section "Breaking changes" "${breaking[@]+"${breaking[@]}"}"
  section "Features" "${features[@]+"${features[@]}"}"
  section "Fixes" "${fixes[@]+"${fixes[@]}"}"
  section "Other changes" "${other[@]+"${other[@]}"}"
}

# Every subject on stdin must be a conventional commit, because a subject
# that is not one is silently counted as "no release".
lint() {
  local subject status=0 seen=0
  while IFS= read -r subject; do
    [[ -n $subject ]] || continue
    seen=$((seen + 1))
    if ! [[ $subject =~ $SUBJECT_RE ]]; then
      echo "not a conventional commit: $subject" >&2
      status=1
    fi
  done
  if ((seen == 0)); then
    echo "no commit subjects were given to check" >&2
    return 1
  fi
  return $status
}

# Commit messages and pull request text carry no agent attribution: no trailer crediting
# an agent as an author, no "generated with" credit, no link to a session. Each is a
# line of the text; a human co-author, or a message that merely talks about an agent,
# is not one.
AGENTS_RE="claude|anthropic|openai|chatgpt|copilot|codex|gemini|cursor|aider|devin|\\[bot\\]"
attribution() {
  local text status=0 line
  text=$(cat)
  if [[ -z ${text//[[:space:]]/} ]]; then
    echo "no text was given to check" >&2
    return 1
  fi
  while IFS= read -r line; do
    if grep -qiE "^[[:space:]]*co-authored-by:.*($AGENTS_RE)" <<<"$line" \
      || grep -qE "^[[:space:]]*Claude-Session:|claude\.ai/code/session" <<<"$line" \
      || grep -qiE "generated (with|by)[^a-z]*($AGENTS_RE)" <<<"$line"; then
      echo "agent attribution is not allowed in a commit message or pull request text: $line" >&2
      status=1
    fi
  done <<<"$text"
  return $status
}

# A binary that reports the wrong version is worse than one that reports
# none, because it will be believed. The version is compiled in from the
# environment at release, so this is the check that the build step passed it.
check_version() {
  local binary=${1:?usage: release.sh check-version BINARY VERSION}
  local expected=${2:?usage: release.sh check-version BINARY VERSION}
  local reported word
  if ! reported=$("$binary" --version 2>&1); then
    echo "$binary --version failed: $reported" >&2
    return 1
  fi
  for word in $reported; do
    if [[ ${word#v} == "$expected" ]]; then
      return 0
    fi
  done
  echo "$binary reports '$reported', not version $expected" >&2
  return 1
}

# The evaluation gate. A release is made only when `heph eval gate` passed for the code being
# released, or when a person has recorded, in a file named for the tag, that they released
# without it and why. The report is one the release workflow's gate job made, or one committed in
# the repository; the override is a file in the repository, so it arrives by pull request.
REPORT=${GATE_REPORT:-evals/gate-report.json}
OVERRIDES=evals/overrides
# Paths a change may touch after the report was made without making the report stale: the
# evaluation's own files and documents. Anything else is code or content that was not evaluated.
UNSHIPPED_RE='^(evals/|docs/|[^/]+\.md$)'
LOGIN_RE='^[A-Za-z0-9]([A-Za-z0-9-]{0,37}[A-Za-z0-9])?$'

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

# The digest of what a release ships at COMMIT: a hash of every file's mode, blob and path that is
# not one of the unshipped paths, so it does not depend on the commit's history. A squash merge
# makes a new commit from the same content, and the digest of the two is the same. The gate
# report records it, and `heph eval gate` computes it the same way (crates/heph/src/eval/digest.rs;
# the test in this file's test and the one there prove they agree).
shipped_digest() {
  local commit=${1:?usage: release.sh shipped-digest COMMIT}
  if ! git cat-file -e "$commit^{commit}" 2>/dev/null; then
    echo "there is no commit $commit in this repository" >&2
    return 1
  fi
  git ls-tree -rz --full-tree "$commit" | tr '\0' '\n' |
    RE=$UNSHIPPED_RE awk -F'\t' '$2 !~ ENVIRON["RE"]' |
    if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi
}

# The value of `key = "value"` in an override file, or nothing.
override_value() {
  sed -nE "s/^$2[[:space:]]*=[[:space:]]*\"([^\"\\\\]*)\"[[:space:]]*\$/\\1/p" "$1" | head -n1
}

# Refuse an override that has no person, no reason or no date, or says anything else.
check_override() {
  local file=$1 person reason date key trimmed
  while IFS= read -r line; do
    [[ -z ${line//[[:space:]]/} || $line == \#* ]] && continue
    key=${line%%[[:space:]=]*}
    case $key in
      person | reason | date) ;;
      *)
        echo "$file: unknown key '$key': an override has a person, a reason and a date, and nothing else" >&2
        return 1
        ;;
    esac
  done <"$file"
  person=$(override_value "$file" person)
  reason=$(override_value "$file" reason)
  date=$(override_value "$file" date)
  if ! [[ $person =~ $LOGIN_RE ]]; then
    echo "$file: person must be the GitHub login of the person who overrode the gate" >&2
    return 1
  fi
  trimmed=${reason//[[:space:]]/}
  if ((${#trimmed} < 10)); then
    echo "$file: reason must say why the gate was overridden, in at least ten characters" >&2
    return 1
  fi
  if ! [[ $date =~ ^[0-9]{4}-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$ ]]; then
    echo "$file: date must be the day of the override, YYYY-MM-DD" >&2
    return 1
  fi
}

# The GitHub login of whoever committed an override file: the login the release workflow read from
# GitHub for the commit that last changed it, when it passed one in RELEASE_OVERRIDE_AUTHOR, and
# otherwise the one in the noreply address the commit was made with. Nothing, for an address that
# names no login.
override_author() {
  local email
  if [[ -n ${RELEASE_OVERRIDE_AUTHOR:-} ]]; then
    echo "$RELEASE_OVERRIDE_AUTHOR"
    return 0
  fi
  email=$(git log -1 --format=%ae -- "$1")
  if [[ $email =~ ^([0-9]+\+)?([A-Za-z0-9-]+)@users\.noreply\.github\.com$ ]]; then
    echo "${BASH_REMATCH[2]}"
  fi
}

# An override is a person's own word that they released without the gate, so the person it names
# must be the one who committed it: a file naming someone else is a claim made in another's name.
check_override_author() {
  local file=$1 person author
  person=$(override_value "$file" person)
  author=$(override_author "$file")
  if [[ -z $author ]]; then
    echo "$file: cannot tell who committed it, because its author's address is not a GitHub noreply address: commit it with yours, or let the release workflow pass the login in RELEASE_OVERRIDE_AUTHOR" >&2
    return 1
  fi
  # Logins are not case sensitive, and the shell here may be one that cannot fold case itself.
  if [[ $(tr '[:upper:]' '[:lower:]' <<<"$person") != "$(tr '[:upper:]' '[:lower:]' <<<"$author")" ]]; then
    echo "$file: names $person, but it was committed by $author: an override names the person who made it" >&2
    return 1
  fi
}

# Whether the report on the gate is good for the commit being released, and why not.
check_report() {
  local target=$1 tag=$2 candidate digest here path ok=1
  if [[ ! -f $REPORT ]]; then
    echo "no gate report at $REPORT: the release workflow's gate job makes one, or record an override in $OVERRIDES/$tag.toml (a GitHub login, a reason of at least ten characters and a date: see evals/README.md)" >&2
    return 1
  fi
  report_standing || return 1
  candidate=$(jq -r '.candidate_commit // ""' "$REPORT")
  digest=$(jq -r '.shipped_digest // ""' "$REPORT")
  if [[ -n $digest ]]; then
    # The report rests on content, not on a commit, so a squash merge or a deleted branch does
    # not matter: it holds when the content to release is the content that was measured.
    if ! [[ $digest =~ ^[0-9a-f]{64}$ ]]; then
      echo "the gate report's shipped_digest is not a sha256: run the evaluation again" >&2
      return 1
    fi
    here=$(shipped_digest "$target") || return 1
    if [[ $here != "$digest" ]]; then
      echo "the gate report measured shipped content $digest, and the content to release is $here: run the evaluation again" >&2
      if [[ $candidate =~ ^[0-9a-f]{40}$ ]] && git cat-file -e "$candidate^{commit}" 2>/dev/null; then
        git diff --name-only "$candidate" "$target" | grep -Ev "$UNSHIPPED_RE" | sed 's/^/  changed since: /' >&2
      fi
      return 1
    fi
  else
    if ! [[ $candidate =~ ^[0-9a-f]{40}$ ]] || ! git cat-file -e "$candidate^{commit}" 2>/dev/null; then
      echo "the gate report names no commit that is in this repository" >&2
      return 1
    fi
    if ! git merge-base --is-ancestor "$candidate" "$target"; then
      echo "the gate report is for $candidate, which is not an ancestor of $target" >&2
      return 1
    fi
    while IFS= read -r path; do
      if ! [[ $path =~ $UNSHIPPED_RE ]]; then
        echo "the gate report is for $candidate, and $path changed after it: run the evaluation again" >&2
        ok=0
      fi
    done < <(git diff --name-only "$candidate" "$target")
    ((ok == 1)) || return 1
  fi
  report_basis
}

# Whether the report says the gate passed, and was made by a suite that was bounded and ran in full.
report_standing() {
  if ! jq -e '.passed == true' "$REPORT" >/dev/null 2>&1; then
    echo "the gate report $REPORT says the gate did not pass" >&2
    return 1
  fi
  # A suite with no budget, or one that did not run all it planned, is not a measurement a
  # release rests on, whatever else the report says.
  if ! jq -e '(.suite.budget_usd // 0) > 0' "$REPORT" >/dev/null 2>&1; then
    echo "the gate report $REPORT was made by a suite with no budget: a replay is always bounded, so run the evaluation again" >&2
    return 1
  fi
  if ! jq -e '(.suite.stopped_by_budget == false) and ((.suite.planned_runs // 0) > 0) and (.suite.completed_runs == .suite.planned_runs)' "$REPORT" >/dev/null 2>&1; then
    echo "the gate report $REPORT was made by an incomplete suite: run the evaluation again" >&2
    return 1
  fi
}

# Whether the report was made under the thresholds and the frozen corpus the repository holds now.
report_basis() {
  local thresholds frozen path ok=0
  thresholds=$(jq -r '.thresholds_sha256 // ""' "$REPORT")
  if [[ $thresholds != "$(sha256_of evals/thresholds.toml)" ]]; then
    echo "the gate report was made under thresholds that are not those of evals/thresholds.toml" >&2
    return 1
  fi
  frozen=$(jq -r '.frozen_sha256 // ""' "$REPORT")
  for path in evals/*/frozen.toml; do
    [[ -f $path && $(sha256_of "$path") == "$frozen" ]] && ok=1
  done
  if ((ok == 0)); then
    echo "the gate report was made against a corpus that is not the frozen one in evals/*/frozen.toml" >&2
    return 1
  fi
}

# Whether any of the commit messages given would bump the version, the way `version` reads them: a
# feat, a fix, a perf, or a breaking change. A squash merge's message is the pull request's title.
would_release() {
  local message
  if (($# == 0)); then
    echo "usage: release.sh would-release MESSAGE..." >&2
    return 2
  fi
  for message in "$@"; do
    if (($(bump_of "$message") > 0)); then
      return 0
    fi
  done
  return 1
}

# The gate report stored for the shipped content DIGEST, printed when it is good for this
# repository's thresholds and corpus. The store is the `gate-reports` branch, which a pull
# request's gate writes `reports/<digest>.json` to; GATE_STORE_DIR names a checkout of it instead.
stored_report() {
  local digest=${1:-} kind=${2:-} tmp status=0 name
  if ! [[ $digest =~ ^[0-9a-f]{64}$ ]]; then
    echo "usage: release.sh stored-report DIGEST (a sha256, as shipped-digest prints it)" >&2
    return 2
  fi
  name=$digest.json
  [[ $kind == --results ]] && name=$digest.results.json
  tmp=$(mktemp)
  if [[ -n ${GATE_STORE_DIR:-} ]]; then
    cp "$GATE_STORE_DIR/reports/$name" "$tmp" 2>/dev/null || status=1
  else
    gh api -H "Accept: application/vnd.github.raw" \
      "repos/${GITHUB_REPOSITORY:?GITHUB_REPOSITORY names the repository}/contents/reports/$name?ref=gate-reports" >"$tmp" 2>/dev/null || status=1
  fi
  if ((status != 0)); then
    rm -f "$tmp"
    echo "no stored gate report for shipped content $digest" >&2
    return 1
  fi
  # The replay's results sit beside the report, which is what vouches for them.
  if [[ $kind == --results ]]; then
    cat "$tmp"
    rm -f "$tmp"
    return 0
  fi
  REPORT=$tmp
  if ! jq -e . "$REPORT" >/dev/null 2>&1; then
    rm -f "$tmp"
    echo "the stored file for $digest is not a gate report" >&2
    return 1
  fi
  if [[ $(jq -r '.shipped_digest // ""' "$REPORT") != "$digest" ]]; then
    rm -f "$tmp"
    echo "the stored report for $digest measured other shipped content than that: run the evaluation again" >&2
    return 1
  fi
  if ! { report_standing && report_basis; }; then
    rm -f "$tmp"
    return 1
  fi
  cat "$tmp"
  rm -f "$tmp"
}

# Reads `--report FILE` off the front of the arguments into REPORT, and leaves the rest in ARGS.
ARGS=()
take_report_option() {
  ARGS=()
  if [[ ${1:-} == --report ]]; then
    if [[ -z ${2:-} ]]; then
      echo "--report needs the file of the gate report" >&2
      exit 2
    fi
    REPORT=$2
    shift 2
  fi
  ARGS=("$@")
}

# Whether TARGET is the commit main points at (TIP). The workflow reads TIP from GitHub, and a
# release made from an older commit is refused: it would tag content main has already moved past.
is_tip() {
  local target=${1:?usage: release.sh is-tip TARGET TIP} tip=${2:-}
  if [[ -z $tip ]]; then
    echo "the tip of main could not be read, so $target is not released" >&2
    return 1
  fi
  if [[ $target != "$tip" ]]; then
    echo "$target is not the tip of main, which is $tip: only the latest main is released, and the run for $tip makes the release" >&2
    return 1
  fi
}

gate_check() {
  take_report_option "$@"
  set -- "${ARGS[@]}"
  local tag=${1:?usage: release.sh gate-check [--report FILE] TAG TARGET} target=${2:?usage: release.sh gate-check [--report FILE] TAG TARGET}
  local file=$OVERRIDES/$tag.toml
  # An override that is there is held to its rules whether or not the gate passed, so that a
  # half-written one is not quietly ignored.
  if [[ -f $file ]]; then
    check_override "$file" || return 1
    check_override_author "$file" || return 1
    echo "the gate is overridden for $tag by $(override_value "$file" person)"
    return 0
  fi
  check_report "$target" "$tag" || return 1
  echo "the gate passed for $(jq -r .candidate_commit "$REPORT")"
}

gate_notes() {
  take_report_option "$@"
  set -- "${ARGS[@]}"
  local tag=${1:?usage: release.sh gate-notes [--report FILE] TAG TARGET} file
  file=$OVERRIDES/$tag.toml
  printf '## Evaluation gate\n\n'
  if [[ -f $file ]]; then
    printf -- '- Override of the gate, recorded in %s: by %s on %s: %s\n' "$file" \
      "$(override_value "$file" person)" "$(override_value "$file" date)" "$(override_value "$file" reason)"
  else
    jq -r '"- The gate passed for commit \(.candidate_commit) against the \(.corpus) corpus: \(.paired_entries) entries, \(.repeats) repeats; the suite spent $\(.suite.spent_usd) of its budget of $\(.suite.budget_usd)."' "$REPORT"
  fi
  printf '\n'
}

case ${1:-} in
  version) version ;;
  notes) notes ;;
  lint) lint ;;
  attribution) attribution ;;
  check-version) check_version "${2:-}" "${3:-}" ;;
  gate-check) gate_check "${@:2}" ;;
  is-tip) is_tip "${2:-}" "${3:-}" ;;
  would-release) would_release "${@:2}" ;;
  stored-report) stored_report "${2:-}" "${3:-}" ;;
  shipped-digest) shipped_digest "${2:-}" ;;
  gate-notes) gate_notes "${@:2}" ;;
  *)
    echo "usage: release.sh version|notes|lint|attribution|check-version BINARY VERSION|gate-check [--report FILE] TAG TARGET|is-tip TARGET TIP|would-release MESSAGE...|stored-report DIGEST [--results]|gate-notes [--report FILE] TAG TARGET|shipped-digest COMMIT" >&2
    exit 2
    ;;
esac
