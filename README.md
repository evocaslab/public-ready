<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/generated/banner-dark.svg">
  <img alt="public-ready" src="brand/generated/banner.svg" width="96">
</picture>

# public-ready

Checks whether a git repo is ready to go public: one line per check, no LLM, nothing written. Making a repo public
publishes its whole history, so the checks read the history too.

Status: experimental. No release is tagged yet (0.2.0 is not released), so checks and output may still change;
[CHANGELOG.md](CHANGELOG.md) lists what changed.

## Install 📦

Rust 1.100 or newer; not on crates.io yet.

```bash
cargo install --locked --git https://github.com/evocaslab/public-ready evocaslab-public-ready
```

## Use 🚀

```bash
public-ready check ../some-repo --quick
```

```text
unknown private-paths      nothing found, but no private names (--private-names is missing or empty): they were not looked for
ok      emails             tracked files and commit identities use safe domains only (history not read: --quick)
ok      license-readme     LICENSE and README.md
ok      agents-disclosure  2 instruction file(s) clean
unknown self-hosted        cannot tell the runner: .github/workflows/release.yml:145 (a workflow of another repo, whose runner is not seen)
UNKNOWN evocaslab/public-ready
```

`--quick` runs only the five cheap checks. Exit code: 0 when all pass, 1 when any fails, 2 when none fails but some is
unknown. `unknown` is never a pass.

## Make it public

`public-ready` only reads. The second program of this repo, [`go-public`](crates/go-public/README.md), makes the change:
it runs the checks, makes the repo public, and turns on secret scanning, push protection, private reports and a ruleset.
Without `--apply` it only says what it would do. A private repo whose old CI runs used a self-hosted runner fails
`old-runs`: delete those runs first, since they would show the runner's name.

```bash
cargo install --locked --git https://github.com/evocaslab/public-ready evocaslab-go-public
go-public OWNER/REPO --clone ../some-repo
```

An AI agent may run it without `--apply`. Making a repo public cannot be undone, so it runs `--apply`
only for a repo that a person allowed by name.

## Docs 📚

- [Usage](docs/usage.md): flags, exit codes, JSON and OmmaScore output, the other commands.
- [Checks](docs/checks.md): what each check looks for and what of the history is read.
- [Configuration](docs/configuration.md): the deny-list, private names and accepted findings.
- [Needs](docs/needs.md): the tools and network each context needs.
- [User stories](docs/user-stories.md): who it is for.
- [Brand](docs/brand.md): name, colours and voice.
- Decision records: [unknown is never a pass](docs/decisions/0001-unknown-is-never-a-pass.md),
  [own mark](docs/decisions/0002-own-mark.md).
- [WHY.md](WHY.md): why this tool exists and when to use another.
- [ARCHITECTURE.md](ARCHITECTURE.md): how it is built.
- [CONTRIBUTING.md](CONTRIBUTING.md): development and releases; [CHANGELOG.md](CHANGELOG.md): what changed.
- [Documentation site](https://docs.evocaslab.com/public-ready/).
- [Security policy](https://github.com/evocaslab/.github/blob/HEAD/SECURITY.md): report a vulnerability privately,
  never in a public issue.

## Use with AI agents 🤖

The skill [skills/public-ready/SKILL.md](skills/public-ready/SKILL.md) tells an agent how to run a check and read the
report. Install it with `npx skills add evocaslab/public-ready`.

## How this is built

Most of this code and documentation is written by AI coding agents (Claude Code and others) under the maintainer's
direction; not every line is reviewed by a person. The working rules are in [AGENTS.md](AGENTS.md).

## License 📄

Code and examples: licensed under either of the Apache License 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the MIT
license ([LICENSE-MIT](LICENSE-MIT)), at your option. Documentation: CC BY 4.0. The name and logo are not licensed;
see [TRADEMARKS.md](TRADEMARKS.md). Contributions: [CONTRIBUTING.md](CONTRIBUTING.md).
