# Brand book: public-ready

public-ready is a command-line tool of EvoCASLab. It has no logo of its own: it carries the lab's umbrella colours and
is written as the plain word **public-ready**. Colours, name and tagline live in
[`brand/brand.yaml`](../brand/brand.yaml); no other file defines them.

- **Model:** branded house, the default for a tool: the ecosystem's colours and a descriptive name.
- **Mark:** none of its own.

## Name

**public-ready**, lower-case everywhere: the repository, the command and the library. The registry package name is
`evocaslab-public-ready`. The name says the question the tool answers.

## Audience

Maintainers who are about to make a repository public, and the AI agents that prepare it for them.

## Mission

Tell a maintainer, before the switch, what making a repository public would publish and what is still missing.

## Vision

No repository becomes public with a secret, a private name or a check nobody ran.

## Values

1. **Unknown is never a pass.** A check that could not run stays visible.
2. **Read-only.** The tool reports; it changes nothing in the repository it checks.
3. **No echo.** A finding names the file and line, never the secret or the name found.
4. **Small.** One binary, no language model, no private list built in.

## Tagline

Know what a public repository would publish.

## Voice

Plain and exact, short sentences, no hype. Name the check, the file and the line.

| Do | Do not |
| --- | --- |
| "`emails` fails: `notes.md:3`" | "possible privacy issues detected" |
| Say what could not run | Call a skipped check a pass |

## Logo rules

- public-ready has no mark. Where a picture is needed, use the EvoCASLab mark unchanged with the word "public-ready"
  next to it in the body font.
- Do not draw a public-ready logo in this repository without a decision recorded in `docs/decisions/`.
