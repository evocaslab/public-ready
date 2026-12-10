---
id: 0001-unknown-is-never-a-pass
status: accepted
date: 2026-12-10
---

# Unknown is never a pass

## Context

Several checks depend on things that may be missing: an external tool, a list of names, the network, rights on GitHub.
A repo is made public once and its history cannot be taken back, so a skipped check must stay visible.

## Considered options

| Option | For | Against |
| --- | --- | --- |
| Skip the check silently | quiet output | a missing tool reads as a pass |
| Fail when a check cannot run | strict | a real finding looks the same as a missing tool |
| A third state, `unknown`, with its own exit code | the gap is visible and separate | callers must handle three codes |

## Decision

A check that cannot run prints `unknown` with the reason. The exit code is 1 on any fail, 2 on unknown only and 0 when
every check passed.

## Consequences

A caller that treats exit 2 as success is wrong. A new check has to say which missing input makes it unknown.
