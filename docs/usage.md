# Usage

## Run from a clone, flags and output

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
  an owner could not be read or there is no owner to read, else 0.
- `private-names tree|history|staged|rules --deny-list FILE` searches for the names of your own deny-list: tracked files
  and file names (`tree REPO...`), every ref's messages and diffs (`history REPO...`), or staged added lines that
  `--base` (default `origin/main`) does not hold (`staged [REPO]`, for a commit hook). See [Deny-list](configuration.md#deny-list).

## The agent skill

The skill [skills/public-ready/SKILL.md](../skills/public-ready/SKILL.md) tells an agent how to run a check and read the
report. The skill runs no scripts and downloads nothing; the `public-ready` binary must be on `PATH`. Install it with
`npx skills add evocaslab/public-ready`, or copy `skills/public-ready/` into the agent's skills
folder.
