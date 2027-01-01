# Instructions for AI agents

`public-ready` checks whether a repo is ready to go public: one `ok`, `fail` or `unknown` line per check, no LLM,
read-only. Keep it simple, readable and easy to extend; prefer the smallest change that solves the task.

## Rules

- The README is the front door: it starts with how to run the tool and changes in the same commit as any command, flag
  or check.
- **No private name in this repo.** The list of private repo names comes only from the `--private-names FILE` input at
  run time. Tests use the invented list in `crates/public-ready/tests/it/common.rs`; never put a real client, repo or
  host name, path or e-mail in code, tests, docs or commit messages.
- **`public-ready` only reads; `go-public` is the one program that changes GitHub.** An agent never runs
  `go-public --apply`: making a repo public is the maintainer's decision. Its tests use the fake GitHub in
  `crates/go-public/tests/it/fake.rs`, never `gh`.
- **Unknown is never a pass.** A check that cannot run prints `unknown <id> <why>`; the exit code is 1 on any fail,
  2 on unknown only, 0 when all pass. Callers parse these lines and codes, so a change to them is a breaking change
  and goes into the changelog. A finding names `file:line`, never the value. With `--format ommascore` the exit code
  follows the `strict@1` verdict: 1 on a reject (any fail, or coverage under 80 %, also from unknowns alone), 2 on an
  accept with any unknown, 0 on an accept with none.
- Every check has its id in `CHECK_IDS` (`src/lib.rs`, output order), an answer in `run_one` and tests in
  `crates/public-ready/tests/it/`.
- Lints live in the root `Cargo.toml` `[workspace.lints]`; every member has `[lints] workspace = true`. Fix a lint, do
  not silence it; suppress only with `#[expect(lint, reason = "...")]`. No `unwrap`, `expect`, `panic` or `println!`
  in production code (test code and test helpers are `cfg(test)`).
- `Cargo.lock` is committed and every command uses `--locked`; `rust-toolchain.toml` pins the compiler and
  `rust-version` equals its minor. Add a dependency only with a reason in `[workspace.dependencies]`.
- Change repo files with the Edit and Write tools, never `cat >`, `sed -i` or a heredoc through Bash.

## Workflow

1. Never edit on `main`: work in a branch inside a worktree (`git worktree add -b <type>/<name> .claude/worktrees/<name>
   origin/main`); push every commit right away.
2. `just q-fast` while editing; `just q-check` (the full gate) before calling it done.
3. Commits are Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`).
4. Land when the gate is green: merge `origin/main` into the branch, then land it into `main` through a pull request
   (or the maintainer's landing tool); the gate runs on the merged tree.

## Development flow

dev-flow: tool

This follows the maintainer's shared practice `practices/dev-flow.md`. A CLI tool, so the library path: no
environments, no deploy, release by tag `vX.Y.Z`. The path is the Atlas model `docs/architecture/dev-flow/`; change it
with the hooks or recipes it describes.

- T0 commit: the `pre-commit` prek hooks. T1 push: the `pre-push` hooks (docs, tests, cargo-deny). T2 landing:
  `just q-check` on the merged tree. T3 after merge: `.github/workflows/check.yml` runs the same gate on push and pull
  request. T4 nightly: `.github/workflows/nightly.yml` (`just q-check` and `just q-secrets` on `main`, daily; a red run blocks the next release tag). No DAST: not a web app.
- `dev-flow.toml` names the tiers; the `dev-flow` prek hook (`tierline check`) holds this section to them, also as its
  own check in `.github/workflows/dev-flow.yml`.
- Release: `just release <version> push`.
- Changelog: a user-visible change adds its line to `CHANGELOG.md` under `Unreleased` in the same commit.
- A refusal at commit or landing is fixed at its cause on the branch, then run again. Never `--no-verify` or `SKIP=`,
  never a hand-written push to main; a weakened gate needs a `Gate-change:` line.
- WIP is committed and pushed to the work branch too. An unlanded or WIP branch merges `origin/main` first, then
  continues, and lands only by the dev flow.
- Conformance: dev-flow

## Tasks live in HQ

This repo keeps no `docs/backlog/B-*.md` files: its tasks live in HQ's backlog (`backlog_repo.source = hub`). Pick,
claim, note, file and close them with the `hq` MCP (`backlog_next`, `backlog_file`, `backlog_done`) or `hq backlog`;
the `no-backlog-files` hook refuses an item file. The old text of an item:
`git log --diff-filter=D -p -- docs/backlog/<id>.md`.

## Layout

- `crates/public-ready/`: package `evocaslab-public-ready`; library `public_ready` (`checks*.rs` the checks,
  `git.rs` what is read from a clone, `cli.rs` the command line) and the `public-ready` binary.
- `crates/go-public/`: package `evocaslab-go-public`; the `go-public` binary and its library.
- `justfile` imports one module per area from `just/<module>.just`; recipes are `<prefix>-<action>` with a one-line
  comment above: `q-` (quality, group `quality`), `dev-` (run and build, group `dev`). The one exception is `release`
  (group `release`): the maintainer's release tooling calls it by that name.
