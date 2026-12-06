# Baseline audit: gazebolang, 2026-11-17

Read-only. Nothing in the repository or its settings was changed. Sources: the
GitHub API for settings, `.github/` and the root of `~/ulungelelwano-lwe-gazebo`
at `333033d`. This is evidence for what a repository baseline contract should
cover, not a verdict on the repository.

Public repository, default branch `main`, no licence, no releases (the importer
has a tag-triggered release workflow), no topics.

## What is in place

| Area | Evidence |
|---|---|
| CI on every pull request and push to main | `ci.yml`: `fmt + clippy` (pedantic, `-D warnings`), `test`, `E2E (local)`, `importer (macOS/Metal)`, `harness` |
| Dependency policy | `deny.toml` (licence allow-list, wildcard bans, advisories) run by `EmbarkStudios/cargo-deny-action` |
| Advisory audit | `audit.yml`: `rustsec/audit-check` on changes to manifests, and weekly (Monday 06:00 UTC) |
| Secret scanning and push protection | both `enabled` in repository settings |
| Default workflow token | `read`, and Actions cannot approve pull requests |
| Fork pull requests | approval required for first-time contributors |
| Secrets not tracked | only `.env.example` is tracked |
| Review on main | 1 approving review, stale reviews dismissed, conversation resolution required, linear history |
| Merge methods | merge commits off; squash and rebase on |
| Pinned toolchain and containers | `rust-toolchain.toml`, Rust `1.99.1` in CI, nix flake, Dockerfile bases at major tags |
| Harness | manifest and vendored skills checked in CI (`harness` job) |

## Gaps

| # | Gap | Evidence | Weight |
|---|---|---|---|
| 1 | No required status checks on `main` | protection `required_status_checks` is null | High: a pull request can merge with CI red or not run |
| 2 | Force pushes to `main` allowed | `allow_force_pushes: true` | High |
| 3 | Admin enforcement off | `enforce_admins: false` | Medium; deliberate bypass is the owner's choice, but it should be a recorded decision |
| 4 | Dependabot alerts and security updates disabled | API: "Dependabot alerts are disabled" | High |
| 5 | No `dependabot.yml`: cargo, npm (`e2e`, `editor`, root), GitHub Actions, Docker | file absent | High |
| 6 | No code scanning | API: "no analysis found" | Medium |
| 7 | Actions pinned by mutable ref, some to a branch | `dtolnay/rust-toolchain@master`, `superfly/flyctl-actions/setup-flyctl@master`, `superfly/fly-pr-review-apps@main`; the rest by major tag; `sha_pinning_required: false` | High for the branch refs, medium for tags |
| 8 | No explicit `permissions:` in any workflow | 0 of 5 files | Medium: relies on the repo-level default |
| 9 | Missing timeouts and concurrency on most workflows | `timeout-minutes` in 1 of 5; `concurrency` in 2 of 5 | Low |
| 10 | No npm audit in CI for the JavaScript packages | `audit.yml` covers cargo only | Medium |
| 11 | No README | `readme: false` in the community profile | High for a public repository |
| 12 | No licence | `licenseInfo: null` | High: public, so by default all rights reserved with no stated terms |
| 13 | No `SECURITY.md`, `CONTRIBUTING.md`, code of conduct, issue or pull request templates, `CODEOWNERS` | community profile health 14% | Medium |
| 14 | Delete-branch-on-merge off | `deleteBranchOnMerge: false` | Low |
| 15 | No coverage, SBOM or provenance for the release | none in workflows | Low until releases matter |

## Things I could not tell

- Whether the `test` gate's secret leaks into logs: not checked.
- Whether `preview.yml`'s use of secrets is safe for fork pull requests: it runs on `pull_request`, which withholds secrets from forks, so it will fail for them rather than leak; not tested.
- Whether any Dependabot or Renovate configuration lives outside the repository.

## Shape this suggests for a baseline

The gaps fall into four kinds, which affect how a baseline is applied:

1. **Files in the repository:** README, licence, `SECURITY.md`, `CONTRIBUTING.md`, templates, `CODEOWNERS`, `dependabot.yml`. Applied by a pull request.
2. **Workflow content:** pinned actions, explicit permissions, timeouts, concurrency, audit and scanning jobs. Applied by a pull request.
3. **Repository settings:** branch protection with required checks, security features, merge methods. Not in git: applied through the API, so it needs the owner's permission and a way to read the current state back.
4. **Judgement:** which licence, whether admins bypass, which checks are required. A baseline can offer defaults but cannot decide these.

Kinds 1 and 2 can be checked and applied by a tool. Kind 3 can be checked
read-only and applied only on request. Kind 4 is a recorded decision per
repository.
