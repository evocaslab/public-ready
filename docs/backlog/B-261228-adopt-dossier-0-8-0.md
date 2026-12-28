---
id: B-261228-adopt-dossier-0-8-0
status: todo
requested: 2026-12-28
area: tooling
priority: 0
size: s
source: adopt-dossier
---

# adopt dossier 0.8.0

evocaslab/dossier released 0.8.0; this repo uses a version no ref names.

## Uses

- `.pre-commit-config.yaml`: `https://github.com/evocaslab/dossier` frozen:

## Dependants of this release

evocaslab/anchor, evocaslab/atlas, evocaslab/auth, evocaslab/brandforge, evocaslab/keel,
evocaslab/needs, evocaslab/ommascore, evocaslab/public-ready, evocaslab/routes,
evocaslab/rs_lib_i_app_root_folder, evocaslab/shelfkeeper, evocaslab/tgferry, evocaslab/tierline,
evocaslab/ui (and 2 not named here)

## Public API

Not compared: the version in use has no tag. Read the CHANGELOG below.

## Changelog highlights

```text
**0.8.0**
- The README `install` block works for a Cargo workspace (the member named after the repo, else the
  only publishable one) and for a `package.json` package (`pnpm add github:<repo>#vX.Y.Z`). A
  `0.0.0` version takes the latest release tag.
- The README `badges` block shows the CI badge of `check.yml` when there is no `ci.yml`.
- Fixed: `check` no longer stops with a traceback at a file that is not UTF-8 or cannot be read.
  That check is `unknown` and names the file; the others still run.
- A repo without `dossier.yaml` is told the command that writes one.
```

## Done when

- This repo uses dossier 0.8.0 and its gate passes.
- New features that replace local code are used, and workarounds the release makes needless are removed.
- With nothing to adopt, the bump is the updater's pull request, merged by the PR step
  (`B-261204-open-prs-have-an-owner`).
