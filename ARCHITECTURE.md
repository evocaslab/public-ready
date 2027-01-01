# Architecture

`public-ready` is one binary over a library crate. It reads a clone of a git repository and, for a few checks, GitHub
and the docs site, and prints one verdict per check. It writes nothing to the repo it checks.

Reviewed against the code on 2026-12-10.

## Context

```mermaid
flowchart LR
    accTitle: public-ready in its surroundings
    accDescr: A maintainer or an agent runs the binary, which reads a git clone, calls external tools and reads GitHub.
    user[Maintainer or AI agent] --> tool[public-ready]
    tool --> clone[(Git clone)]
    tool --> external[gitleaks, dossier, scanner]
    tool --> remote[GitHub and the docs site]
```

## Code map

All paths are under `crates/public-ready/src/`.

| File | Holds |
| --- | --- |
| `lib.rs` | check ids and order, `run_checks`, the verdict and the output line |
| `cli.rs` | commands and flags |
| `agent.rs` | the `check --json` report and the `agent-help` text |
| `ommascore.rs` | `check --format ommascore`: the rows as `check-result/1` records and the `strict@1` verdict |
| `checks.rs` | private paths, e-mails, licence and README |
| `repo_names.rs` | a private repo's name in a line, as a whole name only |
| `scan.rs` | what is read: tracked files, the whole history, `origin`'s mirror; what was not read |
| `secrets.rs` | `history-secrets`: gitleaks over every text and name `scan.rs` reads, without the repo's own settings |
| `accepted.rs` | the `--accepted` list: findings a person accepted, by exact object |
| `runners.rs` | self-hosted runners, from the workflows' YAML |
| `checks_files.rs` | checks on tracked files and the external tools they call |
| `checks_history.rs` | `client-names` over history, tags and the refs of `origin` |
| `checks_remote.rs` | GitHub, docs site, registry and the external scanner |
| `git.rs` | what is read from a clone |
| `fresh_history.rs` | `fresh-history`: a one-commit copy of the tracked files |
| `identity_leak.rs` | `identity-leak`: commit names and e-mails that name a machine |
| `descriptions.rs` | `descriptions`: GitHub descriptions of public repos |

`crates/go-public/src/` is the second program. It uses the library above for git and the workflows, and runs
`public-ready` as a program:

| File | Holds |
| --- | --- |
| `lib.rs` | the order of the checks and steps, and every output line |
| `cli.rs`, `config.rs` | the command line and the `--config` file |
| `clone.rs` | whether the clone is exactly what would go public, and origin's refs |
| `github.rs` | `gh` behind a trait, and the waiting while GitHub has the repo locked |
| `settings.rs` | the security settings and the ruleset |
| `runners.rs` | Actions variables, runner groups and waiting runs |

## Invariants

- `public-ready` never changes GitHub; only `go-public --apply` does. `go-public` makes nothing public when a check
  fails, cannot run, or origin changed since the checks began.

- A check that cannot run is `unknown`, never `ok`.
- A finding names the file and line, never the secret, address or name found.
- No list of private or client names is part of this repo; they arrive as files at run time.
- The network is reached only through the external programs `git`, `gh` and `curl`; the crate links no network library
  (`deny.toml` bans the common ones).
- `fresh-history apply` writes only into a new folder; the source repo is never changed.
