# Checks

| Id | State | What it checks |
| --- | --- | --- |
| `private-paths` | ported | no private folder, absolute home path or listed private repo name in the tracked files, the history or `origin`'s refs; `unknown` without any name in the list |
| `client-names` | new | no name from `--client-names` and no tailnet host in any file version, commit message, identity, file name, ref name or tag, also on every ref of a mirror clone of `origin` (pull refs); `unknown` without the file or with an empty one, for a name under 3 characters, with `--offline` or when `origin` cannot be cloned |
| `emails` | ported | no personal address outside the safe domains in the tracked files, the history, tags, authors, committers, taggers or `origin`'s refs |
| `license-readme` | ported | a LICENSE and a README that names the project |
| `licensing` | new | a tool repo (a root Cargo, npm or Python manifest, no `LICENSE-CONTENT.md`) has `LICENSE-MIT`, `LICENSE-APACHE`, `TRADEMARKS.md`, `REUSE.toml` that passes `reuse lint`, a DCO line in `CONTRIBUTING.md`, the repo owner as copyright holder and no `brand/` in a published package; `unknown` without `reuse` |
| `self-hosted` | ported | every job's `runs-on` is a GitHub-hosted label (also through the job's matrix list), or takes our runner only while the repo is private: `${{ github.event.repository.private && vars.RUNNER && fromJSON(vars.RUNNER) \|\| 'ubuntu-latest' }}` (a reusable workflow may read `inputs.<name>` in place of `vars.RUNNER`). With a `schedule` trigger the condition may be `(github.event_name == 'schedule' \|\| github.event.repository.private)` instead: it passes, but scheduled runs stay on our runner until the `RUNNER` variable is removed, so remove it when going public. Another label, `vars.RUNNER` in any other form, or a reusable workflow's input without that test fails; a runner group, another expression or invalid YAML is `unknown`. A workflow of another repo (`owner/repo/.github/workflows/x.yml@<40-hex sha>`, public repo) is read from GitHub at that commit and judged by the same rules; there `inputs.a \|\| vars.RUNNER \|\| 'label'` is followed with what the call passes, then the input's default, and a `runs-on` passed in `with:` is judged too. A tag or branch ref, a private called repo, an unreadable file, a further nested call, `--offline` or `--quick` is `unknown` |
| `history-secrets` | ported | `gitleaks` over the text of every file version, commit and tag message, identity, file name and ref name, also on every ref of a mirror clone of `origin` (pull refs), with gitleaks' default rules and the rules the repo adds; checksums in lock files are left out; a finding that the repo's own `.gitleaks.toml`, `.gitleaksignore` or a `gitleaks:allow` comment hides is `unknown` and listed as silenced by the repo; `unknown` also without gitleaks, on a shallow clone, with `--offline`, when `origin` cannot be cloned, for a file not read, for a `.gitleaks.toml` that does not load and when gitleaks or git stops early |
| `names` | ported | prefixed library names (not for `publish = false` crates), explicit `[lib]` / `[[bin]]` names, npm `bin` as a mapping; `ok` (n.a.) with no Cargo or npm package to publish; `unknown` when there is none and a manifest cannot be read |
| `package-names` | ported | a published manifest name is `evocaslab-*` (Cargo, PyPI) or `@evocaslab/*` (npm); private manifests and test folders skipped; names listed with a reason in the repo's `allowed-names.toml` (`[[allowed]]`, `name`, `reason`) pass; `unknown` with no manifest |
| `agents-disclosure` | ported | no host, tailnet name, private address or credential location in `AGENTS.md` / `CLAUDE.md` |
| `brand-kit` | ported | a tracked `brand.yaml` and a brand book |
| `architecture-docs` | ported | an architecture page and a user stories or use cases page |
| `dossier` | ported | `dossier check --json`: no check fails or is unknown (`n-a`, nothing to check, is counted apart); `unknown` without a `dossier` binary or when no check ran |
| `readme-current` | new | `dossier check readme-current`: the generated README blocks match the repo; `ok` (n.a.) when `dossier.yaml` declares none; `unknown` without `dossier` 0.7.0 or later |
| `workflows` | ported | a check workflow (push or pull request) and a release workflow (tag or release trigger) |
| `agent-entry` | ported | `AGENTS.md` exists; `CLAUDE.md`, when present, holds only `@AGENTS.md` |
| `backlog-files` | ported | no tracked `docs/backlog/B-*.md` item file |
| `agent-integration` | ported | `skills/<repo>/SKILL.md` (name = folder, no `scripts/`, no fetch) and a README "Use with AI" section |
| `ai-disclosure` | new | a README "How this is built" section that says how AI was used (names AI or an LLM) |
| `community-files` | new | `SECURITY.md`, `CONTRIBUTING.md`, `SUPPORT.md`, `CODE_OF_CONDUCT.md`, a PR template and two issue forms that set `needs-triage`, with `blank_issues_enabled: false`; each the repo's own or from the owner's public `.github` repo; a public repo has private vulnerability reporting on; `unknown` when GitHub must answer and cannot (also `--offline`) |
| `ommascan-scan` | ported | the scanner is wired into a workflow, hook, justfile or `just/*.just`; else `unknown` |
| `public-profile` | ported | runs `--scanner` (`scan static --preset public`); any finding fails, a `vulnerable-by-design` registry lab is `ok`; `unknown` without `--scanner` and `--rules` |
| `registry-plan` | ported | a `shared` registry entry with a description, and a license in each root manifest; `unknown` without `--registry` |
| `github-description` | ported | the GitHub description is one real sentence, equal to the registry's; read through `gh api`; `unknown` when unreadable or `--offline` |
| `github-settings` | ported | secret scanning, push protection, Dependabot alerts, protection or ruleset, SHA pinning, and on a public repo approval of fork pull requests from all external contributors; a private repo is judged on what it can carry; `unknown` when hidden or `--offline` |
| `old-runs` | new | no job of a private repo's Actions runs (all attempts) ran on a self-hosted runner (any runner group but `GitHub Actions`, so a larger GitHub runner in its own group counts too): old runs become readable with the repo and show the runner's name. The detail names run ids and a count; nothing is deleted. A public repo or one without runs is `ok`; `unknown` when runs or jobs cannot be read, past 1000 runs, or `--offline` |
| `docs-site` | ported | the page answers at the org docs site; a private repo needs a Pages deploy workflow; never fails for a public repo; `--offline` is `unknown` |

For a repo with `kind: game` in the registry (a small browser game, or the page that serves our games) four checks ask
for the thing itself: `brand-kit` wants an icon and `TRADEMARKS.md`; `workflows` wants a
workflow that checks each pull request (a job that waits for a repository variable does not count) and takes one that runs
`wrangler deploy` in place of a release; `agent-integration` holds only when the package has a command or exports an
API; `docs-site` wants a README link to the address where the game is played, which must answer once the repo is public.

Every check of the original script is ported. The registry files are read by a small line parser (`repos:` lists of scalar keys, quotes,
`>` and `|` blocks), not a full YAML reader; the network is `gh api` and `curl`.

## What is read

Making a repo public publishes its history, so `private-paths`, `emails` and `client-names` read every version of
every file that any branch, tag or `origin` ref ever held (removed ones too), commit and tag messages, ref names,
file names and identities. A file is read in full when it is UTF-8, UTF-16 or UTF-32 text from end to end, or a PNG or
icon with only known, uncompressed parts (the pixels are not looked at). Of any other file (an archive, a PDF, a JPEG, a
font, a program, text in an older encoding, a Git LFS object) only the readable text is searched: a clean check is then
`unknown`, until each file version is accepted. Extra headers of a commit are not read. Refs of other remotes, the stash and local saves under `refs/backup/` are left out. A finding
names the commit and the file. A check is `unknown` when a part could not be read: a shallow clone, a file over
10 MB, an unreadable file, or `origin` not mirrored (`--offline`).
