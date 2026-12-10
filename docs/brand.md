# Brand book: public-ready

public-ready is a command-line tool of EvoCASLab. It carries the lab's umbrella colours and is written as the plain
word **public-ready**. Colours, name and tagline live in [`brand/brand.yaml`](../brand/brand.yaml); no other file
defines them.

- **Model:** branded house, the default for a tool: the ecosystem's colours and a descriptive name.
- **Mark:** a **draft** of its own, not accepted yet ([decision 0002](decisions/0002-own-mark.md)).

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

## Logo rules (draft)

An open frame with a check leaving through the gap: checked first, then out.

| File | Use |
| --- | --- |
| [`brand/logo-mark.svg`](../brand/logo-mark.svg) | the mark; follows the light or dark colour scheme |
| [`brand/logo-mark-light.svg`](../brand/logo-mark-light.svg) | on a light background, where no scheme applies |
| [`brand/logo-mark-dark.svg`](../brand/logo-mark-dark.svg) | on a dark background, where no scheme applies |
| [`brand/logo-mark-animated.svg`](../brand/logo-mark-animated.svg) | page header: draws once; still under reduced motion |

- The name stands next to the mark in the body font; there is no drawn wordmark.
- Keep clear space of one stroke width around the mark; smallest size 16 px.
- The frame is the glass colour and the check the accent; do not recolour, fill or rotate them.
- `docs/site/` holds copies (`logo.svg` is the animated file, `favicon.svg` the still one): change `brand/` first.
- The maintainer may reject the draft; until a decision, do not use it outside this repository and its docs page.
