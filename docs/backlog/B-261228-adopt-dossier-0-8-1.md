---
id: B-261228-adopt-dossier-0-8-1
status: todo
requested: 2026-12-28
area: tooling
priority: 0
size: s
source: adopt-dossier
---

# adopt dossier 0.8.1

evocaslab/dossier released 0.8.1; this repo uses a version no ref names.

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
**0.8.1**
- Fixed: the README `badges` license badge of a dual-licensed package names the manifest's licenses;
  GitHub's badge showed "not identifiable by github".
- `registry --live` asks a URL again (after 2, 8 and 20 s) when the host answers 429 or 5xx, or does
  not answer, so one bad answer no longer stops a release.
- **Needs link:** with `needs: true`, the `Needs:` line of the README block ends in an "all needs"
  link to `docs/needs.md` when that page exists; `dossier registry --write` makes it a tag URL in
  `README.registry.md`, and `check` fails on an older block.
```

## Done when

- This repo uses dossier 0.8.1 and its gate passes.
- New features that replace local code are used, and workarounds the release makes needless are removed.
- With nothing to adopt, the bump is the updater's pull request, merged by the PR step
  (`B-261204-open-prs-have-an-owner`).
