# Changelog

User-visible changes to `public-ready`. Add a line under `Unreleased` in the commit that makes the change; a release
renames that section to `## [<version>] - <date>`. Internal-only changes are not listed.

## [Unreleased] (0.2.0)

- `self-hosted` judges a workflow of another repo that is public and pinned by a full commit sha, with the values the
  call passes, instead of answering `unknown`. It reads GitHub, so `--offline` and `--quick` still answer `unknown`.
- New check `old-runs`: a private repo with an Actions run on a self-hosted runner fails, since the run and the
  runner's name become readable with the repo. It only reports the run ids.
- `package-names` is `ok` (n.a.) for a repo with no package manifest at all, no longer `unknown`: there is no name to
  read. A manifest that does not parse is still `unknown`.
- `public-profile`: a relative `--registry` path now makes the `security-allow.yaml` (`--osv-allow`) path absolute
  before running the scanner inside the checked repo.
- A private name inside a longer one no longer leaves the longer one's tail in a redacted detail, and a deny-list
  pattern with a dotted or dotless `i` now matches.
- A folder that is not a git repo is an error for `fresh-history` and `unknown` for the checks that read tracked files,
  no longer an empty repo.
- `licensing` accepts `Copyright <year> <owner>` without `(c)`.
- `descriptions` with no owner to read prints `unknown` and exits 2, no longer `OK`.
- `go-public`: other `gh` errors no longer use up the waits for a locked repo.
- `names` filters `variants/` before checking whether a repo has a binary crate, `ai-disclosure` skips fenced code
  blocks when looking for headings, and `public-profile` makes relative `--scanner` and `--rules` paths absolute
  before running inside the checked repo.
- `emails` no longer misses an address right after an escaped `\n`, `\r` or `\t` in a string.
- `client-names` reads `origin`'s other refs for tailnet hosts also without a `--client-names` list.
- `fresh-history` names `public-ready check` as the next step instead of a recipe the repo does not have.
- New program `go-public`: makes a GitHub repo public only after its checks pass, then turns on secret scanning, push
  protection, private vulnerability reports, approval of outside workflow runs and a ruleset, and reads each back. A
  dry run unless `--apply`; your own checks and steps come from `--config FILE`. `public-ready` still only reads.
- `licensing`: a crate with `publish = false` or `publish = []` no longer fails for a `brand/` folder.
- `self-hosted`: the line with `(github.event_name == 'schedule' || github.event.repository.private)`, for a workflow
  with a `schedule` trigger, now passes; the detail says to remove the `RUNNER` variable when going public.
- `dossier` and `readme-current`: when the `dossier` binary is missing, the `unknown` hint now says to install
  `dossier` 0.7.0 or later instead of naming a nonexistent `just setup-extras` recipe.
- `workflows` ignores `#` comment lines, and `agent-entry` checks tracked files so an untracked `AGENTS.md` fails.
- Docs: the README is a short front page; the checks, configuration, other commands and needs are in `docs/` pages.
- Docs: `WHY.md`, linked from the README, says why `public-ready` exists, when to use another tool and how it compares.
- `public-profile`: a failing line now names up to five findings (rule or advisory id and path, worst severity first,
  never the message); the state and the exit code stay the same.
- `history-secrets`: an `--accepted` entry that matches nothing is named in the detail (`skip-unused`), after a run
  that read the whole history; the state and the exit code do not change.
- `history-secrets`: a repo's `.gitleaks.toml` path allowlist can no longer hide custom-rule findings or silence
  default-rule findings in commit messages, identities or names.
- `github-settings`: an unreadable Dependabot alerts, branch protection or rulesets endpoint is now `unknown` instead of
  `ok` or `fail` (a setting that is really off still fails).
- Registry parser: a nested list inside a repo entry (such as `tags:` with `- cli`) no longer drops the keys after it.
- `package-names`: an allowed Cargo or npm package name containing `_` is now accepted.
- `history-secrets`: an empty file no longer shifts the line number of later findings, and text outside files is scanned
  in overlapping pieces under the repo's settings too so a key across a chunk border is not reported as silenced.
- `self-hosted`: a `runs-on` that takes our runner only while the repo is private passes (the exact line is in the
  README). A reusable workflow whose runner is an input without that test now fails (it was `unknown`).
- History checks no longer read local saves under `refs/backup/`: they are never pushed, so they cannot fail a repo.
- `kind: game` in the registry: `brand-kit`, `workflows`, `agent-integration` and `docs-site` have a rule of their own
  for small browser games (README, Checks). Other kinds and repos without a registry entry are judged as before.
- New check `readme-current`, after `dossier`: the README blocks that `dossier readme` generates match the repo. A repo
  that declares none is `ok` (n.a.); without `dossier` 0.7.0 or later it is `unknown`.
- `dossier`: with dossier 0.7.0, checks with nothing to check (`n-a`) are no longer counted as ok in the detail; it
  is `unknown` when no check ran or one has a status this version does not know.
- `private-paths` no longer reports the checked repo's own name (`owner/repo` or bare).
- `private-paths` finds a private repo's name as a whole name only, no longer inside a longer one such as
  `owner/widget-kit` for `owner/widget`.
- `names`: a repo with no Cargo or npm package to publish is `ok` (n.a.), no longer `unknown`; it stays `unknown`
  when a manifest there cannot be read.

Checks no longer say `ok` for what they did not look at. A repo that passed before can now turn red:

- `private-paths` and `emails` read the whole history and every ref of `origin`: removed files, commit and tag
  messages, ref names, identities and UTF-16 files. A home path, address or private name anywhere there is `fail`.
- `private-paths` is `unknown` without a `--private-names` list, or with an empty one.
- `private-paths`, `emails`, `client-names` and `history-secrets` are `unknown` on a shallow clone; the first three
  also with `--offline` (when there is an `origin`) and for a file over 10 MB or unreadable.
- `client-names` is `unknown` with an empty list or a name under 3 characters.
- `emails`: an address at the end of a sentence, or in a file such as `clock.py` that was taken for a lock file, is
  now `fail`.
- `self-hosted`: any `runs-on` label that is not GitHub's (label lists and bare labels) is `fail`; a runner group,
  an expression whose values are not in the job's matrix or a workflow that is not valid YAML is `unknown`.
- `history-secrets` also scans commit and tag messages.
- `history-secrets` reads the history with gitleaks' default rules, not with the checked repo's settings. What only the
  repo's `.gitleaks.toml`, `.gitleaksignore` or a `gitleaks:allow` comment hides is `unknown`, listed as "silenced by
  the repo"; rules the repo adds still count. Files that `.gitattributes` marks as binary are read too.
- `history-secrets` reads every ref of `origin`, pull refs included, and is `unknown` with `--offline` (when there is an
  `origin`) or when `origin` cannot be cloned.
- `fresh-history apply` also commits tracked files that an ignore rule names, and compares the new commit with the
  source's commit: a file that is missing or differs there is a failure.
- Library: `history_secrets` moved from `checks_files` to `secrets` and takes the `Options`.
- `package-names` is `unknown` for a manifest that does not parse, and no longer counts a name allowed by
  `allowed-names.toml` as prefixed.
- A private name, client name or personal address is cut out of every detail.
- `self-hosted`: a job that calls a workflow of another repo is `unknown`, since its runner is not seen.
- `agents-disclosure` reads instruction files of any size and encoding up to 10 MB; one it cannot read is `unknown`.
- `private-paths`, `emails`, `client-names` and `history-secrets` are `unknown` for a history with a file that is not
  Unicode text from end to end, a PNG or an icon with only known, uncompressed parts: archives, PDFs, JPEGs, fonts,
  programs, older text encodings and Git LFS pointers. Accept each such file version with `--accepted`.
- `history-secrets` also reads binary and UTF-16 files, lock files (their checksums left out), changes made in a merge
  commit, tagged files, and the names of files, refs and people. A finding names the object id and gitleaks' rule.
- `history-secrets` is `unknown`, not `fail`, for a `.gitleaks.toml` that does not load, and `unknown` when git stops
  the scan early.
- Every history check ignores this clone's `info/grafts` and replace refs.
- `check --accepted FILE`: a list, kept outside the checked repo, of findings a person accepts. An entry covers one
  finding: git object, place, rule and a fingerprint of the value, with a reason. `history-secrets` lists every finding
  with these, never the value.
- `history-secrets` gives gitleaks long texts in overlapping pieces, so a key at the border of two is found.
- Library: `Options` has the new field `accepted`.
- No longer findings: a Windows path with a placeholder (`C:\Users\<you>`), and names such as `logo@dark.png` or
  `getty@tty1.service`.
- `self-hosted`: a command flag such as `--deny-self-hosted-runners` in a workflow is no longer reported as a
  self-hosted runner.
- `github-settings` counts only active branch rulesets; `registry-plan` parses manifests for real license fields.

## [0.1.0] - 2026-12-23

- `docs-site`: when the repo's GitHub metadata cannot be read (for example a rate limit), the line says so instead of
  "no site yet"; the verdict stays `unknown`.

- New `private-names` commands (`tree`, `history`, `staged`, `rules`): search a repo, its history or its staged changes
  for the names of a deny-list file that stays out of git; a hit never shows the name.

- A release carries binary archives for Linux, macOS and Windows, with `SHA256SUMS` and build attestations.
- New check `community-files` (25 lines now): security, contributing, support and conduct files, issue forms and a PR
  template (the repo's own or the owner's `.github` defaults), blank issues off, private vulnerability reporting.
- `github-settings`: a public repo with Actions also needs approval for all external contributors' fork pull requests.
- New check `ai-disclosure` (24 lines now): the README has a "How this is built" section that says how AI was used.
- `names`: a library with `publish = false` (also inherited from the workspace) keeps its name, as in `package-names`.
- `names`: a repo whose only manifests are private `package.json` files is `ok` (n.a.), no longer `unknown`.
- Documentation is CC BY 4.0; the name and logo are reserved (`TRADEMARKS.md`); contributions need a sign-off.
- New check `licensing` (23 lines now): the licence layout of a public tool repo; `unknown` without the `reuse` tool.
- `check --json` (one document with `schema_version`) and `agent-help`; an agent skill in `skills/public-ready/`.
- `check`: the readiness checks, one `ok`, `fail` or `unknown` line each; `--quick` and `--offline`.
- `package-names`: a repo's tracked `allowed-names.toml` (`[[allowed]]` with `name` and `reason`) records a product name kept on purpose; an entry without a reason allows nothing.
- `is-public`, `fresh-history`, `identity-leak` and `descriptions` commands.
- `--version` shows the build next to the version.
- `check --format ommascore`: one OmmaScore `check-result/1` record per check, and the exit code from the `strict@1`
  verdict (an accept with any `unknown` check exits 2). The line format stays the default.
- `client-names` check and `--client-names FILE`: client names and tailnet hosts anywhere in the history, tags and
  `origin`'s pull refs.
- A documentation page at <https://docs.evocaslab.com/public-ready/>: install, example runs, exit codes, the checks,
  what to do when one does not pass, and a draft mark.
