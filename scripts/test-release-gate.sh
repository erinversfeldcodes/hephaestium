#!/usr/bin/env bash
# Tests for `release.sh gate-check` and `release.sh gate-notes`: a release is made only on a
# passing gate report for the commit being released, or on a person's recorded override. The
# repository, the reports and the overrides here are made in a scratch directory, so this proves
# what the check accepts and refuses. It does not prove what the evaluation itself measures.
# The assertions pass the status of a condition as an argument, which is a command substitution.
# shellcheck disable=SC2046
set -uo pipefail

release=$(cd "$(dirname "$0")" && pwd)/release.sh
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
failures=0

pass() { echo "ok   $1"; }
fail() {
  echo "FAIL $1" >&2
  failures=$((failures + 1))
}
expect() {
  if [[ $2 -eq 0 ]]; then pass "$1"; else fail "$1"; fi
}

sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

repo=$scratch/repo
mkdir -p "$repo"
git -C "$repo" init -q -b main
git -C "$repo" config user.name fixture
git -C "$repo" config user.email fixture@example.invalid
commit() { git -C "$repo" add -A && git -C "$repo" commit -q -m "$1" && git -C "$repo" rev-parse HEAD; }

mkdir -p "$repo/evals/synthetic" "$repo/crates"
printf 'min_entries = 5\n' >"$repo/evals/thresholds.toml"
printf 'corpus = "synthetic"\n' >"$repo/evals/synthetic/frozen.toml"
echo one >"$repo/crates/code.rs"
first=$(commit "feat: the code")

# report <commit> <passed> [thresholds-sha] [frozen-sha]: write the gate report for a candidate.
report() {
  jq -n --arg c "$1" --argjson p "$2" \
    --arg t "${3:-$(sum "$repo/evals/thresholds.toml")}" \
    --arg f "${4:-$(sum "$repo/evals/synthetic/frozen.toml")}" \
    '{schema_version: 0, passed: $p, date: "2026-12-04", candidate_commit: $c, corpus: "synthetic",
      thresholds_sha256: $t, frozen_sha256: $f, paired_entries: 6, repeats: 3,
      suite: {spent_usd: 4.2, budget_usd: 25}}' >"$repo/evals/gate-report.json"
}
check() { (cd "$repo" && "$release" gate-check "$1" "${2:-HEAD}" 2>&1); }
notes() { (cd "$repo" && "$release" gate-notes "$1" "${2:-HEAD}" 2>&1); }

# ---- a passing report for the commit being released ----
report "$first" true
head=$(commit "test: the evaluation report")
out=$(check v1.0.0); status=$?
expect "a passing report for a commit the release descends from, with only evals changed since, is accepted" $status
expect "the notes say it passed, for which commit and corpus" $([[ $(notes v1.0.0) == *"passed"*"$first"*"synthetic"* ]] && echo 0 || echo 1)

# ---- a failing report ----
report "$first" false
commit "test: a failing report" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report of a gate that failed is refused" $([[ $status -ne 0 && $out == *"did not pass"* ]] && echo 0 || echo 1)

# ---- no report at all ----
rm "$repo/evals/gate-report.json"
commit "test: no report" >/dev/null
out=$(check v1.0.0); status=$?
expect "no report and no override is refused and says what to supply" $([[ $status -ne 0 && $out == *"evals/gate-report.json"* && $out == *"evals/overrides/v1.0.0.toml"* ]] && echo 0 || echo 1)

# ---- a report for code that has since changed ----
report "$first" true
echo two >"$repo/crates/code.rs"
commit "feat: the code changed after the report" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report older than a change to code is refused, naming the file" $([[ $status -ne 0 && $out == *"crates/code.rs"* ]] && echo 0 || echo 1)

# ---- only evals and docs changed since ----
git -C "$repo" reset -q --hard "$head"
echo words >"$repo/docs.md"
commit "docs: words" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report is still good after a change that touches only evals and documents" $status

# ---- thresholds or corpus changed since the report ----
printf 'min_entries = 2\n' >"$repo/evals/thresholds.toml"
commit "test: loosened the thresholds" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report made under other thresholds is refused" $([[ $status -ne 0 && $out == *"thresholds"* ]] && echo 0 || echo 1)
printf 'min_entries = 5\n' >"$repo/evals/thresholds.toml"
printf 'corpus = "changed"\n' >"$repo/evals/synthetic/frozen.toml"
commit "test: another corpus" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report made against a corpus that is not the frozen one is refused" $([[ $status -ne 0 && $out == *"frozen"* ]] && echo 0 || echo 1)
printf 'corpus = "synthetic"\n' >"$repo/evals/synthetic/frozen.toml"
commit "test: the frozen corpus again" >/dev/null

# ---- a report for a commit that is not an ancestor ----
git -C "$repo" checkout -q -b elsewhere "$first"
echo other >"$repo/crates/other.rs"
other=$(commit "feat: elsewhere")
git -C "$repo" checkout -q main
report "$other" true
commit "test: a report for another line" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report for a commit that is not an ancestor of the release is refused" $([[ $status -ne 0 && $out == *"not an ancestor"* ]] && echo 0 || echo 1)

# ---- a report that names the content, not the commit, so a squash merge does not break it ----
digest() { (cd "$repo" && "$release" shipped-digest "${1:-HEAD}" 2>&1); }
# report_digest <commit> <digest>: a passing report that carries the digest of what it measured.
report_digest() {
  report "$1" true
  jq --arg d "$2" '. + {shipped_digest: $d}' "$repo/evals/gate-report.json" >"$repo/evals/gate-report.tmp" &&
    mv "$repo/evals/gate-report.tmp" "$repo/evals/gate-report.json"
}
unknown=0123456789abcdef0123456789abcdef01234567
d1=$(digest)
expect "the digest of shipped content is a sha256" $([[ $d1 =~ ^[0-9a-f]{64}$ ]] && echo 0 || echo 1)
echo words >"$repo/more.md"
mkdir -p "$repo/docs" && echo words >"$repo/docs/page.txt" && echo more >"$repo/evals/note.txt"
commit "docs: words, a page and an eval note" >/dev/null
expect "the digest does not change with documents and evals, which the release does not ship" $([[ $(digest) == "$d1" ]] && echo 0 || echo 1)
echo three >"$repo/crates/code.rs"
commit "feat: the code changed again" >/dev/null
expect "the digest changes with a change to shipped code" $([[ $(digest) != "$d1" ]] && echo 0 || echo 1)
expect "the digest of a commit that is not in the repository is refused" $([[ $(digest "$unknown") == *"$unknown"* ]] && echo 0 || echo 1)

# a squash merge: the measured commit lives on a branch that main never contains, and is then gone
git -C "$repo" checkout -q -b feature
echo squashed >"$repo/crates/code.rs"
measured=$(commit "feat: the change as measured")
dm=$(digest "$measured")
git -C "$repo" checkout -q main
git -C "$repo" checkout -q "$measured" -- crates/code.rs
commit "feat: the change, squashed (#1)" >/dev/null
report_digest "$measured" "$dm"
commit "test: a report for the measured branch" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report whose commit a squash merge left out of main is accepted when the shipped content is the same" $status
git -C "$repo" branch -q -D feature
report_digest "$unknown" "$dm"
commit "test: a report whose commit no longer exists" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report whose commit is gone is accepted on the same content" $status
expect "the notes say which commit and corpus it rests on" $([[ $(notes v1.0.0) == *"passed"*"$unknown"*"synthetic"* ]] && echo 0 || echo 1)
echo four >"$repo/crates/code.rs"
commit "feat: code changed after the report" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report is refused when shipped content changed since, and says to run the evaluation again" $([[ $status -ne 0 && $out == *"shipped content"* && $out == *"run the evaluation again"* ]] && echo 0 || echo 1)
echo three >"$repo/crates/code.rs"
git -C "$repo" checkout -q "$measured" -- crates/code.rs
report_digest "$unknown" "not-a-digest"
commit "test: a report with a malformed digest" >/dev/null
out=$(check v1.0.0); status=$?
expect "a report with a digest that is not a sha256 is refused" $([[ $status -ne 0 && $out == *"digest"* ]] && echo 0 || echo 1)
report "$first" true
commit "test: the earlier report, with no digest" >/dev/null

# ---- overrides ----
report "$first" false
# override <tag> <file text> [author email]: commit an override as that author, by default the
# GitHub noreply address of the login the passing overrides below name.
override() {
  mkdir -p "$repo/evals/overrides"
  printf '%s' "$2" >"$repo/evals/overrides/$1.toml"
  GIT_AUTHOR_EMAIL=${3:-1234+erinversfeldcodes@users.noreply.github.com} commit "test: an override" >/dev/null
}
override v2.0.0 $'person = "erinversfeldcodes"\nreason = "the gate cannot run until the corpus is frozen"\ndate = "2026-12-05"\n'
out=$(check v2.0.0); status=$?
expect "a person's override with a reason and a date lets a failing release through" $status
n=$(notes v2.0.0)
expect "the notes record who overrode the gate, why and when" $([[ $n == *"erinversfeldcodes"* && $n == *"the gate cannot run until the corpus is frozen"* && $n == *"2026-12-05"* && $n == *"override"* ]] && echo 0 || echo 1)
out=$(check v2.0.1); status=$?
expect "an override names a tag, and does not carry to another" $([[ $status -ne 0 && $out == *"did not pass"* ]] && echo 0 || echo 1)

override v3.0.0 $'reason = "because"\ndate = "2026-12-05"\n'
out=$(check v3.0.0); status=$?
expect "an override with no person is refused" $([[ $status -ne 0 && $out == *"person"* ]] && echo 0 || echo 1)
override v3.1.0 $'person = "erinversfeldcodes"\ndate = "2026-12-05"\n'
out=$(check v3.1.0); status=$?
expect "an override with no reason is refused" $([[ $status -ne 0 && $out == *"reason"* ]] && echo 0 || echo 1)
override v3.2.0 $'person = "erinversfeldcodes"\nreason = "   "\ndate = "2026-12-05"\n'
out=$(check v3.2.0); status=$?
expect "an override whose reason is blank is refused" $([[ $status -ne 0 && $out == *"reason"* ]] && echo 0 || echo 1)
override v3.3.0 $'person = "not a login!"\nreason = "a long enough reason"\ndate = "2026-12-05"\n'
out=$(check v3.3.0); status=$?
expect "an override whose person is not a GitHub login is refused" $([[ $status -ne 0 && $out == *"person"* ]] && echo 0 || echo 1)
override v3.4.0 $'person = "some-bot[bot]"\nreason = "a long enough reason"\ndate = "2026-12-05"\n'
out=$(check v3.4.0); status=$?
expect "an override by a bot is refused" $([[ $status -ne 0 && $out == *"person"* ]] && echo 0 || echo 1)
override v3.5.0 $'person = "erinversfeldcodes"\nreason = "a long enough reason"\ndate = "yesterday"\n'
out=$(check v3.5.0); status=$?
expect "an override with no date is refused" $([[ $status -ne 0 && $out == *"date"* ]] && echo 0 || echo 1)
override v3.6.0 $'person = "erinversfeldcodes"\nreason = "a long enough reason"\ndate = "2026-12-05"\nextra = "x"\n'
out=$(check v3.6.0); status=$?
expect "an override with a key it does not know is refused" $([[ $status -ne 0 && $out == *"extra"* ]] && echo 0 || echo 1)

# ---- who made the override ----
override v5.0.0 $'person = "someone-else"\nreason = "a long enough reason"\ndate = "2026-12-05"\n'
out=$(check v5.0.0); status=$?
expect "an override that names a person other than the one who committed it is refused, naming both" $([[ $status -ne 0 && $out == *"someone-else"* && $out == *"erinversfeldcodes"* ]] && echo 0 || echo 1)
override v5.1.0 $'person = "ErinVersfeldCodes"\nreason = "a long enough reason"\ndate = "2026-12-05"\n' erinversfeldcodes@users.noreply.github.com
out=$(check v5.1.0); status=$?
expect "a login is compared without regard to case, and the older noreply form without an id is read" $status
override v5.2.0 $'person = "erinversfeldcodes"\nreason = "a long enough reason"\ndate = "2026-12-05"\n' erin@example.invalid
out=$(check v5.2.0); status=$?
expect "an override committed with an address that names no login is refused unless the login is given" $([[ $status -ne 0 && $out == *"RELEASE_OVERRIDE_AUTHOR"* ]] && echo 0 || echo 1)
out=$(cd "$repo" && RELEASE_OVERRIDE_AUTHOR=erinversfeldcodes "$release" gate-check v5.2.0 HEAD 2>&1); status=$?
expect "the login the release workflow read from GitHub stands in for an address that names none" $status
out=$(cd "$repo" && RELEASE_OVERRIDE_AUTHOR=someone-else "$release" gate-check v5.2.0 HEAD 2>&1); status=$?
expect "a login from GitHub that is not the person named is refused" $([[ $status -ne 0 && $out == *"someone-else"* ]] && echo 0 || echo 1)
git -C "$repo" reset -q --hard "$head"
report "$first" false

# A bad override is refused even where a passing report would have let the release through.
git -C "$repo" reset -q --hard "$head"
report "$first" true
override v4.0.0 $'person = ""\nreason = "a long enough reason"\ndate = "2026-12-05"\n'
out=$(check v4.0.0); status=$?
expect "a refused override is not quietly replaced by a passing report" $([[ $status -ne 0 && $out == *"person"* ]] && echo 0 || echo 1)

[[ $failures -eq 0 ]] || { echo "$failures failed" >&2; exit 1; }
echo "all passed"
