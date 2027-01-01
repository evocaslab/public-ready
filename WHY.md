# Why public-ready exists

`public-ready` runs a pre-flight checklist on a git repository before it goes public, for maintainers and coding agents
who want one read-only, no-LLM report (`ok`, `fail` or `unknown`, where `unknown` is never a pass) over both tracked
files and the git history. It checks for secrets, private repo names, client names, home paths, personal email
addresses, licences, workflows, documentation and GitHub settings. A finding names a place (`file:line`, or a commit
and a file), never the leaked value.

## In plain words

`public-ready` is a pre-flight safety checklist to run before making a private code repository public. Because publishing
a repository exposes its entire past, it scans both your current files and your commit history for accidental
leaks—such as secrets, private or client names, personal email addresses, missing licenses, or missing documentation. It
never edits your files and does not use AI; it simply prints one `ok`, `fail`, or `unknown` line per check, pointing to
the exact file and line number when something needs attention. Any developer, team, or coding agent preparing to
open-source a project can use it to catch mistakes before anyone else sees them.

For example, running `public-ready check ../some-repo` might report `fail emails notes.txt:4` if a private email address
is still in a tracked file, or end with `READY` when every check passes.

## When not to use it

- You want ongoing repository structure, manifest and CI hygiene linting with auto-fixes and editor diagnostics: use
  [alint](https://github.com/zeropier/alint).
- You already maintain rulesets for [Repolinter](https://github.com/todogroup/repolinter) (archived).
- You only need secret scanning across git history or directories, with SARIF or baseline reports: use
  [Gitleaks](https://github.com/gitleaks/gitleaks) directly (`public-ready` calls it for `history-secrets`).
- You need to know whether leaked secrets are still live, or to scan sources other than git such as S3: use
  [TruffleHog](https://github.com/trufflesecurity/trufflehog).
- You want a pre-commit hook with a tracked `.secrets.baseline` file to stop new secrets in staged diffs: use
  [detect-secrets](https://github.com/Yelp/detect-secrets).
- You want to score the supply-chain security practices of an open-source repository: use
  [OpenSSF Scorecard](https://github.com/ossf/scorecard).
- You only need per-file SPDX licence and copyright compliance or an SPDX bill of materials: use the
  [REUSE tool](https://github.com/fsfe/reuse-tool) directly (`public-ready` calls `reuse lint` for `licensing`).
- Your repository does not follow this project's conventions (several checks expect them, such as package prefixes, a
  brand kit, `dossier` and a registry): pick the focused tools instead.
- You need a released, stable tool: this one is experimental and no release is tagged yet.

## Compared with

Checked on 2026-12-31.

| Tool | What it does better | What it does not do of this job | Pick it instead when |
| --- | --- | --- | --- |
| [alint](https://github.com/zeropier/alint) | Bundled ecosystem and CI rulesets, auto-fixes (`alint fix`), editor support, SARIF and pull request annotations. | Says it is not a secret scanner. | you want rules that keep a repository tidy on every change |
| [Repolinter](https://github.com/todogroup/repolinter) | Composable rulesets over files, with external conditions (`linguist`, `licensee`) and a `--git` URL mode. | Archived; secret and name patterns are yours to write. | you already have its rulesets |
| [Gitleaks](https://github.com/gitleaks/gitleaks) | Secret scanner for git, directories and stdin, with `--redact`, `--baseline-path` and several report formats. Its README calls it feature complete, with security patches only from now on. | Secrets only. | secrets are all you need to find |
| [TruffleHog](https://github.com/trufflesecurity/trufflehog) | Scans git and other sources (such as S3 and Docker images) and checks whether found credentials are live. | Secrets only; checking a credential calls its provider. | you must know which leaked secrets still work |
| [detect-secrets](https://github.com/Yelp/detect-secrets) | Pre-commit hook with a `.secrets.baseline` file that blocks new secrets in staged changes. | Built to stop new secrets, not to audit the whole history. | an old codebase should stop gaining secrets |
| [OpenSSF Scorecard](https://github.com/ossf/scorecard) | Scores security practices such as pinned dependencies, branch protection, token permissions and signed releases. | Rates security practices, not whether private names or emails are in the history. | the repository is public and you want a security rating |
| [REUSE tool](https://github.com/fsfe/reuse-tool) | Checks and adds per-file SPDX licence and copyright data, downloads licence texts and writes SPDX documents. | Licensing and copyright only. | licensing is the only thing to fix |

## go-public

`go-public` is a separate program because it changes things and `public-ready` promises not to. It joins three steps that
exist apart: check the repo and its history, make it public, and turn on what only a public repo can have. Checked on
2027-01-01.

| Tool | What it does better | What it does not do of this job | Pick it instead when |
| --- | --- | --- | --- |
| [`gh repo edit --visibility`](https://cli.github.com/manual/gh_repo_edit) | The official command; `go-public` calls it. It can also turn on secret scanning and push protection. | Checks nothing in the repo; `gh ruleset` only views rulesets. | you have checked the repo and set it up by hand |
| [Terraform GitHub provider](https://github.com/integrations/terraform-provider-github) | Keeps visibility, security settings and rulesets of many repos in code, with a plan and a state. | We found no check of the content or history in its repository documentation. | you manage a whole organization as code |
| [safe-settings](https://github.com/github/safe-settings) | Applies an organization's settings and rulesets all the time and puts back manual changes. | Runs as a service or a scheduled job, not for one repo's one switch. | settings must stay the same after the switch |
| [OpenSourceSafeCheck](https://github.com/SYA1N2007/OpenSourceSafeCheck) | A read-only check before open-sourcing. | Describes itself as read-only, so the switch and the settings stay yours. | you want a second opinion next to `public-ready` |

What stays out of it: keeping settings in step later, creating repos, and making a repo private again (copies and forks
made in between stay public).

## What stays out

- **Live credential verification** (as [TruffleHog](https://github.com/trufflesecurity/trufflehog) does):
  `public-ready` reports where a finding is and does not try the credential.
- **Git history rewriting** (as [git-filter-repo](https://github.com/newren/git-filter-repo) does): `public-ready`
  does not modify the checked repository (`fresh-history apply` writes a one-commit copy into a new folder).
- **Repository size analysis** (as [git-sizer](https://github.com/github/git-sizer) does): useful next to a pre-public
  check, but a separate question.
- **Dependency licence clearance, SBOMs and vulnerability pipelines** (as
  [OSS Review Toolkit](https://github.com/oss-review-toolkit/ort) does): these belong in their own compliance pipeline.
- **Ongoing security scoring and SPDX annotation:** left to
  [OpenSSF Scorecard](https://github.com/ossf/scorecard) and the [REUSE tool](https://github.com/fsfe/reuse-tool).

## Sources

- <https://github.com/zeropier/alint>
- <https://github.com/todogroup/repolinter>
- <https://github.com/gitleaks/gitleaks>
- <https://github.com/trufflesecurity/trufflehog>
- <https://github.com/Yelp/detect-secrets>
- <https://github.com/ossf/scorecard>
- <https://github.com/fsfe/reuse-tool>
- <https://github.com/newren/git-filter-repo>
- <https://github.com/github/git-sizer>
- <https://github.com/oss-review-toolkit/ort>
- <https://github.com/cli/cli> (`repo edit` and `ruleset`)
- <https://github.com/integrations/terraform-provider-github>
- <https://github.com/github/safe-settings>
- <https://github.com/SYA1N2007/OpenSourceSafeCheck>
