---
name: public-ready
description: Check whether a git repository is ready to go public with the public-ready CLI - history secrets, private paths, client names, e-mails, licence, workflows, docs and GitHub settings, one ok, fail or unknown per check. Use before a repo is made public, or when asked what still blocks the switch.
license: MIT OR Apache-2.0
compatibility: Needs the public-ready binary on PATH and git. Some checks also use gh and a scanner; without them they report unknown.
---

# public-ready: what would a public repo publish?

This skill runs no scripts of its own and downloads nothing. It describes how to call the `public-ready` binary and
read its report. The tool is read-only and uses no LLM.

## Run a check

```bash
public-ready check . --json
```

- `--offline` reads nothing from the network; the GitHub, docs site, `community-files` and (with an `origin`)
  history checks then say `unknown`.
- `--quick` runs only the cheap checks. It is not proof of readiness.
- `public-ready agent-help` prints the commands, report keys and exit codes of the installed version.

## Read the report

One JSON document with `schema_version` 1, `verdict` (`ready`, `fail`, `unknown`), `exit_code` and `results`, one
object per check (`check`, `status`, `detail`).

Exit codes of the lines and `--json`:

| Exit code | Meaning |
| --- | --- |
| 0 | every check passed |
| 1 | a check failed, or an input could not be read |
| 2 | nothing failed, but a check could not run; this is not a pass |

## OmmaScore records

`public-ready check . --format ommascore` prints one OmmaScore `check-result/1` JSON record per check instead, with the
`strict@1` verdict on stderr. Use it only when a program wants those records. It cannot be combined with `--json` (usage
error, exit 2). Its exit code follows the verdict: 0 accept with no `unknown`, 1 reject, 2 accept with an `unknown`, or
the repo or a names file cannot be read.

## Rules

- Never report `unknown` as passed. Say which tool or input was missing.
- A finding names the file and line, not the value. Do not copy a suspected secret or address into a report.
- Making a repository public publishes its whole history. Do not change visibility, settings or history yourself;
  hand the report to the maintainer.
