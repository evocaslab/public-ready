<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/generated/banner-dark.svg">
  <img alt="public-ready" src="brand/generated/banner.svg" width="96">
</picture>

# public-ready

Checks whether a git repo is ready to go public: one line per check, no LLM, nothing written. Making a repo public
publishes its whole history, so the checks read the history too.

Status: experimental. No release is tagged yet (0.2.0 is not released), so checks and output may still change;
[CHANGELOG.md](CHANGELOG.md) lists what changed.

Documentation: <https://docs.evocaslab.com/public-ready/>.

Why this tool exists and when to use another: [WHY.md](WHY.md).

## In plain words

`public-ready` is a pre-flight safety checklist to run before making a private code repository public. Because publishing
a repository exposes its entire past, it scans both your current files and your commit history for accidental
leaks—such as secrets, private or client names, personal email addresses, missing licenses, or missing documentation. It
never edits your files and does not use AI; it simply prints one `ok`, `fail`, or `unknown` line per check, pointing to
the exact file and line number when something needs attention. Any developer, team, or coding agent preparing to
open-source a project can use it to catch mistakes before anyone else sees them.

For example, running `public-ready check ../some-repo` might report `fail emails notes.txt:4` if a private email address
is still in a tracked file, or end with `READY` when every check passes.

## Quick start

Install (Rust 1.100 or newer; not on crates.io yet), then check a repository:

```bash
cargo install --locked --git https://github.com/evocaslab/public-ready evocaslab-public-ready
public-ready check ../some-repo
```

From a clone of this repository the same runs as `just dev-run`:

```bash
just dev-run check ../some-repo
just dev-run check ../some-repo --private-names ~/private-names.txt
just dev-run check ../some-repo --registry ../registry --scanner ./scanner --rules ../scanner/rules
just dev-run check ../some-repo --offline
```

Inputs besides the repo are flags, so the tool runs without them and the checks that need one print `unknown`:
`--registry DIR` (`shared/*.yaml`, optional `private/*.yaml` and `security-allow.yaml`), `--scanner FILE` and
`--rules DIR` (also `PUBLIC_READY_SCANNER`, `PUBLIC_READY_RULES`), `--offline` (no GitHub, no docs site), `--quick`
(only the five cheap checks: `private-paths`, `emails`, `license-readme`, `agents-disclosure`, `self-hosted`; it
reads tracked files and commit identities, not the history or `origin`).
`public-ready is-public OWNER/REPO --registry DIR` exits 0 when the registry marks the repo public, else 1.

Each line is `ok`, `fail` or `unknown` (the check could not run, or is not built yet), the check id and a detail that
names `file:line`, never the value. A last line gives the verdict (`READY`, `FAIL` or `UNKNOWN`). Exit code: 0 when all
pass, 1 when any fails, 2 when none fails but some is unknown. `unknown` is never a pass.

`check --json` prints the same result as one JSON document: `schema_version`, `tool`, `version`, `repo`, `verdict`
(`ready`, `fail`, `unknown`), `exit_code` and `results` (`check`, `status`, `detail`), with the same exit codes.
`public-ready agent-help` prints this contract. `--json` cannot be combined with `--format` (below): clap refuses the
pair with a usage error, exit 2.

`--format ommascore` (the default is `--format line`, the output above) prints one
[OmmaScore](https://github.com/evocaslab/ommascore) `check-result/1` JSON record per check on stdout, and the `strict@1`
verdict on stderr:

```bash
just dev-run check ../some-repo --format ommascore
```

In a record `ok` is `pass`, `fail` is `fail` and `unknown` stays `unknown`; every check has `weight` 50 and
`confidence` 100. Any fail rejects. An `unknown` lowers coverage, and `strict@1` rejects under 80 % coverage. It can
still say `accept` for a run with a few `unknown` records and no fail, and the exit code is then 2: `unknown` is never a
pass.

| Exit code | `--format ommascore` |
| --- | --- |
| 0 | `accept` and no `unknown` record |
| 1 | `reject`: any fail, or coverage under 80 % |
| 2 | `accept` with an `unknown` record; or undecidable (the repo or a names file cannot be read) |

## Make it public

`public-ready` only reads. The second program of this repo, [`go-public`](crates/go-public/README.md), makes the change:
it runs the checks, makes the repo public, and turns on secret scanning, push protection, private reports and a ruleset.
Without `--apply` it only says what it would do:

```bash
cargo install --locked --git https://github.com/evocaslab/public-ready evocaslab-go-public
go-public OWNER/REPO --clone ../some-repo
```

An AI agent may run it without `--apply`. Making a repo public cannot be undone, so `--apply` is a person's decision.

## Use with AI agents

The skill [skills/public-ready/SKILL.md](skills/public-ready/SKILL.md) tells an agent how to run a check and read the
report. It runs no scripts and downloads nothing; the `public-ready` binary must be on `PATH`. Install it with
`npx skills add evocaslab/public-ready`, or copy `skills/public-ready/` into the agent's skills
folder.

How it is built: [ARCHITECTURE.md](ARCHITECTURE.md). Who it is for: [docs/user-stories.md](docs/user-stories.md). Name,
colours and voice: [docs/brand.md](docs/brand.md). Why it is so: decision records, for example
[unknown is never a pass](docs/decisions/0001-unknown-is-never-a-pass.md) ([all of them](docs/decisions/)).

Report a vulnerability privately, never in a public issue: see the
[security policy](https://github.com/evocaslab/.github/blob/HEAD/SECURITY.md).

## Checks

| Id | State | What it checks |
| --- | --- | --- |
| `private-paths` | ported | no private folder, absolute home path or listed private repo name in the tracked files, the history or `origin`'s refs; `unknown` without any name in the list |
| `client-names` | new | no name from `--client-names` and no tailnet host in any file version, commit message, identity, file name, ref name or tag, also on every ref of a mirror clone of `origin` (pull refs); `unknown` without the file or with an empty one, for a name under 3 characters, with `--offline` or when `origin` cannot be cloned |
| `emails` | ported | no personal address outside the safe domains in the tracked files, the history, tags, authors, committers, taggers or `origin`'s refs |
| `license-readme` | ported | a LICENSE and a README that names the project |
| `licensing` | new | a tool repo (a root Cargo, npm or Python manifest, no `LICENSE-CONTENT.md`) has `LICENSE-MIT`, `LICENSE-APACHE`, `TRADEMARKS.md`, `REUSE.toml` that passes `reuse lint`, a DCO line in `CONTRIBUTING.md`, the repo owner as copyright holder and no `brand/` in a published package; `unknown` without `reuse` |
| `self-hosted` | ported | every job's `runs-on` is a GitHub-hosted label (also through the job's matrix list), or takes our runner only while the repo is private: `${{ github.event.repository.private && vars.RUNNER && fromJSON(vars.RUNNER) \|\| 'ubuntu-latest' }}` (a reusable workflow may read `inputs.<name>` in place of `vars.RUNNER`). With a `schedule` trigger the condition may be `(github.event_name == 'schedule' \|\| github.event.repository.private)` instead: it passes, but scheduled runs stay on our runner until the `RUNNER` variable is removed, so remove it when going public. Another label, `vars.RUNNER` in any other form, or a reusable workflow's input without that test fails; a runner group, another expression or invalid YAML is `unknown` |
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
| `docs-site` | ported | the page answers at the org docs site; a private repo needs a Pages deploy workflow; never fails for a public repo; `--offline` is `unknown` |

For a repo with `kind: game` in the registry (a small browser game, or the page that serves our games) four checks ask
for the thing itself: `brand-kit` wants an icon and `TRADEMARKS.md`; `workflows` wants a
workflow that checks each pull request (a job that waits for a repository variable does not count) and takes one that runs
`wrangler deploy` in place of a release; `agent-integration` holds only when the package has a command or exports an
API; `docs-site` wants a README link to the address where the game is played, which must answer once the repo is public.

Every check of the original script is ported. The registry files are read by a small line parser (`repos:` lists of scalar keys, quotes,
`>` and `|` blocks), not a full YAML reader; the network is `gh api` and `curl`.

## Other commands

```bash
just dev-run fresh-history plan ../some-repo
just dev-run fresh-history apply ../some-repo ../some-repo-public
just dev-run identity-leak check --root ../workspace
just dev-run identity-leak config --root ../workspace
just dev-run descriptions evocaslab --registry ../registry
```

- `fresh-history plan REPO [--root DIR]` prints what a one-commit copy would carry and leave behind (history,
  untracked files, links, submodules), warns about private-looking tracked paths and lists the maintainer's next steps.
  `apply REPO TARGET` copies the tracked files, also those an ignore rule names, into a new repo with one commit,
  compares the two commits byte for byte and prints the next steps. It refuses an existing target or a source with uncommitted changes; the old repo is never touched.
  `REPO` is a folder, `owner/repo` or a bare name looked up under `--root/repos/*/`. Exit 1 on any refusal or failure.
- `identity-leak [check|config]` (with `check`: `[REPO...] [--root DIR] [--host NAME...]`; with `config`: `[REPO...] [--root DIR]`) reads every `--root/repos/<owner>/<repo>` clone
  (and the root itself when no `REPO` is named). `check` prints `owner/repo: N` flagged commits and one indented line
  per finding (a known host name, a host-like email domain, a serial-like token); the known names are this machine's
  host name, `--host`, and the ids and `hostnames:` of `--root/registry/shared/machines.yaml`. `config` lists clones
  whose own git config sets `user.*` and prints the command that removes it (it never edits). Exit 1 on any finding;
  with no subcommand it runs `check`.
- `descriptions [OWNER...] [--registry DIR]` lists every public repo (`gh repo list`) whose description is empty,
  generic, short or differs from the registry's; without owners it takes the registry's. Exit 1 on any bad one, 2 when
  an owner could not be read, else 0.
- `private-names tree|history|staged|rules --deny-list FILE` searches for the names of your own deny-list: tracked files
  and file names (`tree REPO...`), every ref's messages and diffs (`history REPO...`), or staged added lines that
  `--base` (default `origin/main`) does not hold (`staged [REPO]`, for a commit hook). See [Deny-list](#deny-list).

## Deny-list

The `private-names` commands read one TOML file that stays on your machine:

```toml
names = ["Some Client"]                     # whole words, any case
patterns = ['acme-[a-z]+']                  # regular expressions, any case; look-around works
[exceptions]
"infra/services.yaml" = ["Some Client"]     # that file may hold that entry
```

A hit shows its rule as `rule#N` (names first, then patterns, from 1), never the name, so a report can be shared. Exit
code: 0 no hit, 1 a hit, 2 when the list is missing, empty or invalid, or git fails. `tree --apply-exceptions` drops the
content hits that `exceptions` allows (`staged` always does); `tree --files-stdin` reads only the NUL-separated
`name[TAB new name]` items on stdin. Files over 2 MB and binary files are not read by `tree`.

## What is read

Making a repo public publishes its history, so `private-paths`, `emails` and `client-names` read every version of
every file that any branch, tag or `origin` ref ever held (removed ones too), commit and tag messages, ref names,
file names and identities. A file is read in full when it is UTF-8, UTF-16 or UTF-32 text from end to end, or a PNG or
icon with only known, uncompressed parts (the pixels are not looked at). Of any other file (an archive, a PDF, a JPEG, a
font, a program, text in an older encoding, a Git LFS object) only the readable text is searched: a clean check is then
`unknown`, until each file version is accepted. Extra headers of a commit are not read. Refs of other remotes, the stash and local saves under `refs/backup/` are left out. A finding
names the commit and the file. A check is `unknown` when a part could not be read: a shallow clone, a file over
10 MB, an unreadable file, or `origin` not mirrored (`--offline`).

## Private names

`--private-names FILE` holds one repo name (`owner/repo`) per line; blank lines and lines starting with `#` are
ignored, case is ignored. A name found in a tracked file or the history fails `private-paths`, except the checked
repo's own name. The file stays on your
machine: this repo never holds a real list. Without the flag, or with an empty list, a clean `private-paths` is
`unknown`: nothing was looked for.

A name counts only as a whole name: `owner/widget` is not found in `owner/widget-kit` or `not-owner/widget`. It still
counts with any dot behind it (`owner/widget.git`, `owner/widget.yaml`), in `_owner/widget_`, in a URL, and right after an escape or percent code (`\n`, `%3A`).

`--client-names FILE` has the same format, one client name per line (a repo name or a display name; `-`, `_`, a space and nothing between words are the same). `client-names` reports the commit and file, never the name.

## Accepted findings

`--accepted FILE` is a TOML list of findings that a person has read and accepts, such as an invented key in a test. Keep
it outside the checked repo; a list inside it is refused, and so is one with an incomplete entry.

```toml
[[accepted]]
object = "<object id of the file version, 40 characters>"
place = "line 3"
finding = "aws-access-token"
fingerprint = "0123456789abcdef"
reason = "an invented key in a test"

[[accepted]]
object = "<object id of the unread file, 40 characters>"
finding = "not-read"
reason = "a photo, looked at by hand"
```

An entry covers one finding. `history-secrets` lists every finding with its `object` (the full git object id of a file
version, or of the commit or tag of a message or name), `place`, rule (`finding`) and `fingerprint`, the start of the
value's SHA-256; the value is never shown. A changed file, another place or another value is a new finding. `not-read` is
for a file version that was not read in full, has no `place` or `fingerprint`, and counts for all four checks that read
the history.

An entry that matches nothing is named in the detail of `history-secrets` (`skip-unused: ... number 2`, counted from 1
in the file). It is a warning: the state and the exit code do not change. It is only said when the whole history was
read: not with `--quick`, a shallow clone, `origin` not mirrored, a repo `.gitleaks.toml` that does not load, or a
finding that fails the check. An entry for a file version that was not read in full is never called unused.

## Development

`just q-fast` while editing, `just q-check` before calling it done. See [AGENTS.md](AGENTS.md).
`just release <version> push` tags `v<version>` after the gate; changes are listed in [CHANGELOG.md](CHANGELOG.md).
crates.io shows `README.registry.md`, a copy with absolute links: after a README or version change run
`dossier registry --write` ([dossier](https://github.com/evocaslab/dossier)).

## How this is built

Most of this code and documentation is written by AI coding agents (Claude Code and others) under the maintainer's
direction. Changes pass the repository's automated checks before they land: tests, lints, secret and dependency scans.
Not every line is reviewed by a person. The working rules are in [AGENTS.md](AGENTS.md).

## Needs

Generated from `needs.yaml` (`needs render`; install: `uv tool install evocaslab-needs==0.1.2`).

<!-- needs:begin (generated by scripts/needs.py render; do not edit) -->
| Need | Contexts | Level | Why |
| --- | --- | --- | --- |
| `git` (tool) | run, develop, test, release | required | the checks read the repo through git |
| `cargo` (tool) | develop, test, release | required | builds, lints and tests the crate |
| `cargo-nextest` (tool) | develop, test, release | required | the gate runs the tests with it |
| `cargo-deny` (tool) | develop, release | required | the gate checks advisories, licenses and sources |
| `just` (tool) | develop, release | required | the gate and the release are recipes |
| `prek` (tool) | develop, release | required | runs the gate hooks |
| `uv` (tool) | develop | required | installs prek and the needs app |
| `node` (tool) | develop | optional | the markdownlint hook runs on Node |
| `gh` (tool) | run, develop | optional | reads the GitHub description and settings |
| `curl` (tool) | run | optional | reads the docs site |
| `gitleaks` (tool) | run | optional | history-secrets scans git history with gitleaks |
| `dossier` (tool) | run | optional | the dossier and readme-current checks run `dossier check` |
| `reuse` (tool) | run | optional | the licensing check runs `reuse lint` |
| `crates.io,static.crates.io,github.com` (network) | develop, test, release | required | the first build fetches crates and the advisory database |
<!-- needs:end -->

## License

Code and examples: licensed under either of the Apache License 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the MIT
license ([LICENSE-MIT](LICENSE-MIT)), at your option. Documentation: CC BY 4.0. The name and logo are not licensed;
see [TRADEMARKS.md](TRADEMARKS.md). Contributions: [CONTRIBUTING.md](CONTRIBUTING.md).
