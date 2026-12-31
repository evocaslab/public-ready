# Why public-ready exists

`public-ready` runs a pre-flight checklist on a git repository before it goes public, for maintainers and coding agents
who want one read-only, no-LLM report (`ok`, `fail`, or `unknown`, where `unknown` is never a pass) over both tracked
files and the full git history. It checks for secrets, private repo names, client names, home paths, personal email
addresses, licences, workflows, documentation, and GitHub settings, reporting `file:line` or git object ids without
printing the leaked values. No single active tool combines full-history leak checks (secrets, private and client names,
personal emails) with publishing-readiness checks in one checklist.

## When not to use it

- You want ongoing repository structure, manifest, and CI hygiene linting with auto-fixes and editor diagnostics: use
  [alint](https://github.com/zeropier/alint).
- You maintain an existing ruleset built on [Repolinter](https://github.com/todogroup/repolinter) (archived and
  read-only).
- You only need secret scanning across git history or directories, with SARIF or baseline reports: use
  [Gitleaks](https://github.com/gitleaks/gitleaks) directly (`public-ready` calls it for `history-secrets`).
- You need to know whether leaked secrets are still live, or to scan non-git sources such as S3 or Slack: use
  [TruffleHog](https://github.com/trufflesecurity/trufflehog).
- You want a pre-commit hook with a tracked `.secrets.baseline` file to stop new secrets in staged diffs: use
  [detect-secrets](https://github.com/Yelp/detect-secrets).
- You want to score the supply-chain security posture of a hosted open-source repository: use
  [OpenSSF Scorecard](https://github.com/ossf/scorecard).
- You only need per-file SPDX licence and copyright compliance or an SPDX bill of materials: use the
  [REUSE tool](https://github.com/fsfe/reuse-tool) directly (`public-ready` calls `reuse lint` for `licensing`).
- Your repository does not follow this project's conventions (several checks target a specific org layout, such as
  package prefixes, a brand kit, `dossier`, and a registry): pick the focused tools above instead.

## Compared with

| Tool | What it does better | What it does not do of this job |
| --- | --- | --- |
| [alint](https://github.com/zeropier/alint) ([docs](https://alint.org)) | Bundled ecosystem and CI rulesets, mechanical auto-fixes (`alint fix`), editor LSP, SARIF and PR annotations | Explicitly not a secret scanner; does not audit full git history and `origin` refs for secrets, personal emails, or private/client names |
| [Repolinter](https://github.com/todogroup/repolinter) | Composable JSON/YAML rulesets (`extends`), external axioms (`linguist`, `licensee`), remote checking via `--git` | Archived and read-only; no built-in secret, personal email, or private/client-name audit (`git-grep-commits` and `file-not-contents` take hand-written regexes) |
| [Gitleaks](https://github.com/gitleaks/gitleaks) | Dedicated secret scanner for git, directories, and stdin, with `--redact`, `--baseline-path`, and JSON/SARIF/CSV/JUnit/template reports | Secrets only; does not check personal emails, private/client-name lists, licences, workflows, or GitHub settings |
| [TruffleHog](https://github.com/trufflesecurity/trufflehog) | Scans git history plus cloud and chat sources (such as S3, container images, Slack), and checks whether credentials are live (`--only-verified`) | Secrets only; live verification makes network calls to provider APIs; does not check licences, docs, personal emails, or private/client names |
| [detect-secrets](https://github.com/Yelp/detect-secrets) | Plugin-based pre-commit hook with `.secrets.baseline` auditing to block new secrets in staged diffs | Built for incremental diffs rather than auditing full git history, personal emails, private/client names, licences, or repo settings |
| [OpenSSF Scorecard](https://github.com/ossf/scorecard) | Evaluates supply-chain security practices (pinned dependencies, branch protection, token permissions, dangerous workflows, signed releases, vulnerabilities) | Targets hosted repository security posture rather than a private clone's history for secrets, personal emails, or private/client names |
| [REUSE tool](https://github.com/fsfe/reuse-tool) | Checks and annotates per-file SPDX licence and copyright metadata (`reuse lint`, `REUSE.toml`), downloads licence texts, and outputs SPDX bills of materials | Licensing and copyright only; does not scan git history, secrets, personal emails, private/client names, or GitHub settings |

Checked on 2026-12-31.

## What stays out

- **Live credential verification** (such as [TruffleHog](https://github.com/trufflesecurity/trufflehog) `--only-verified`):
  calling third-party APIs conflicts with offline-capable, deterministic pre-flight checks.
- **Git history rewriting** (such as [git-filter-repo](https://github.com/newren/git-filter-repo)): `public-ready` does
  not modify the checked repository (`fresh-history apply` only writes a one-commit copy into a new folder); rewriting
  history belongs in a dedicated rewriter.
- **Repository size and object bloat analysis** (such as [git-sizer](https://github.com/github/git-sizer)): useful
  alongside a pre-public check, but separate from leak and publishing-readiness checks.
- **Dependency licence clearance, SBOMs, and vulnerability pipelines** (such as
  [OSS Review Toolkit (ORT)](https://github.com/oss-review-toolkit/ort)): full software composition analysis belongs in
  its own compliance pipeline.
- **Post-publish supply-chain scoring and SPDX file annotation** (such as
  [OpenSSF Scorecard](https://github.com/ossf/scorecard) and [REUSE tool](https://github.com/fsfe/reuse-tool)):
  `public-ready` invokes `reuse lint` instead of reimplementing SPDX tooling, and leaves ongoing security scoring to
  Scorecard.

## Sources

- <https://github.com/zeropier/alint>
- <https://alint.org>
- <https://github.com/todogroup/repolinter>
- <https://github.com/gitleaks/gitleaks>
- <https://github.com/trufflesecurity/trufflehog>
- <https://github.com/Yelp/detect-secrets>
- <https://github.com/ossf/scorecard>
- <https://github.com/fsfe/reuse-tool>
- <https://github.com/newren/git-filter-repo>
- <https://github.com/github/git-sizer>
- <https://github.com/oss-review-toolkit/ort>
