---
id: B-261228-adopt-dossier-0-8-2
status: todo
requested: 2026-12-28
area: tooling
priority: 0
size: s
source: adopt-dossier
---

# adopt dossier 0.8.2

evocaslab/dossier released 0.8.2; this repo uses a version no ref names.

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
**0.8.2**
- The README `badges` block shows a release badge of the latest tag, not of the latest GitHub
  release, and only once `CHANGELOG.md` names a version.
- Fixed: the license badge links the license file that exists (`LICENSE.md` or `LICENSE.txt` too),
  in the README blocks and the masthead.
- The `install` block of a Cargo command-line tool says `--locked` when the repo has a `Cargo.lock`.
```

## Done when

- This repo uses dossier 0.8.2 and its gate passes.
- New features that replace local code are used, and workarounds the release makes needless are removed.
- With nothing to adopt, the bump is the updater's pull request, merged by the PR step
  (`B-261204-open-prs-have-an-owner`).
