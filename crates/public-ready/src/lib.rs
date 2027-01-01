//! public-ready: what a public repo would publish, checked without an LLM and read-only.
//!
//! Making a repo public publishes its whole history, so the checks read the history too. Each check gives one line,
//! `ok`, `fail` or `unknown` (the check could not run, or is not built yet); `unknown` is never a pass. The exit
//! code is 1 when any check fails, 2 when none fails but some is unknown, 0 when all pass. A finding names the file
//! and line, never the secret or address itself. The [`ommascore`] module gives the same rows as `check-result/1`
//! records, with the exit code of an `OmmaScore` verdict.
//!
//! This replaced an earlier Python script. Known difference from it: lines split at `\n` and `\r\n` only
//! (Python's `splitlines` also splits at form feeds and Unicode separators), so a finding's line number can differ in
//! files that contain those.

pub mod accepted;
pub mod agent;
pub mod checks;
pub mod checks_community;
pub mod checks_files;
pub mod checks_game;
pub mod checks_history;
pub mod checks_licensing;
pub mod checks_remote;
pub mod cli;
mod content;
pub mod descriptions;
pub mod fresh_history;
pub mod git;
pub mod identity_leak;
pub mod ommascore;
pub mod private_names;
mod repo_names;
pub mod runners;
pub mod scan;
pub mod secrets;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One check's verdict.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// The check passed.
    Ok,
    /// The check found a problem.
    Fail,
    /// The check could not run, or is not built yet; never a pass.
    Unknown,
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Ok => "ok",
            Self::Fail => "fail",
            Self::Unknown => "unknown",
        })
    }
}

/// A check's state and a short detail (a finding names `file:line`, never the value).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Outcome {
    /// The verdict.
    pub state: State,
    /// Why, in one line.
    pub detail: String,
}

impl Outcome {
    /// A passing outcome.
    pub fn ok(detail: impl Into<String>) -> Self {
        Self {
            state: State::Ok,
            detail: detail.into(),
        }
    }

    /// A failing outcome.
    pub fn fail(detail: impl Into<String>) -> Self {
        Self {
            state: State::Fail,
            detail: detail.into(),
        }
    }

    /// An outcome that is neither pass nor fail.
    pub fn unknown(detail: impl Into<String>) -> Self {
        Self {
            state: State::Unknown,
            detail: detail.into(),
        }
    }
}

/// One output row: the check id and its outcome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    /// The check id, as in the first column of the output.
    pub id: &'static str,
    /// What the check found.
    pub outcome: Outcome,
}

/// Every check id in output order, the same order as `public_ready.py`.
pub const CHECK_IDS: [&str; 27] = [
    "history-secrets",
    "private-paths",
    "client-names",
    "emails",
    "license-readme",
    "licensing",
    "names",
    "package-names",
    "agents-disclosure",
    "self-hosted",
    "brand-kit",
    "architecture-docs",
    "dossier",
    "readme-current",
    "workflows",
    "agent-entry",
    "backlog-files",
    "agent-integration",
    "ai-disclosure",
    "community-files",
    "ommascan-scan",
    "public-profile",
    "registry-plan",
    "github-description",
    "github-settings",
    "old-runs",
    "docs-site",
];

/// What the caller gives the checks besides the repo folder.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Repo names that must not appear in a tracked file or the history (`owner/repo`, one per entry); empty makes
    /// a clean `private-paths` print `unknown`. They come only from the `--private-names` file, never from this crate.
    pub private_names: Vec<String>,
    /// Client names that must not appear anywhere in the history, from the `--client-names` file; `None` (no file)
    /// makes a clean `client-names` print `unknown`.
    pub client_names: Option<Vec<String>>,
    /// Do not read the network: `github-description`, `github-settings`, `old-runs` and `docs-site` print `unknown`, and
    /// `community-files` reads the clone only.
    pub offline: bool,
    /// The registry folder (`shared/*.yaml`, optional `private/*.yaml` and `security-allow.yaml`); without it the
    /// checks that need it print `unknown`.
    pub registry: Option<PathBuf>,
    /// The external scanner binary `public-profile` runs; without it that check prints `unknown`.
    pub scanner: Option<PathBuf>,
    /// The scanner's rules folder.
    pub rules: Option<PathBuf>,
    /// The network reader; `None` is the real one (`gh` and `curl`), tests inject a fake.
    pub remote: Option<Arc<dyn checks_remote::Remote>>,
    /// Run only the cheap checks in [`QUICK_IDS`] (no history scan, no network).
    pub quick: bool,
    /// Findings a person accepted, from the `--accepted` file outside the checked repo.
    pub accepted: accepted::Accepted,
    /// The mirror of `origin` the history checks share; `None` makes each check clone its own.
    pub mirrored: Option<Arc<scan::Mirrored>>,
}

/// The checks `--quick` keeps: no network and no slow scan, the set a repo-wide conformance sweep can afford.
pub const QUICK_IDS: [&str; 5] = [
    "private-paths",
    "emails",
    "license-readme",
    "agents-disclosure",
    "self-hosted",
];

/// Run every check on one clone; a check that cannot read its input is `unknown`, never a pass.
///
/// A private name, a client name or a personal address a check found is cut out of every detail.
#[must_use]
pub fn run_checks(repo: &Path, options: &Options) -> Vec<Row> {
    let mut options = options.clone();
    if !options.quick && options.mirrored.is_none() {
        // A failure here shows up again in each check that needs the mirror.
        options.mirrored = scan::mirror_of(repo, &options).ok();
    }
    CHECK_IDS
        .iter()
        .filter(|id| !options.quick || QUICK_IDS.contains(id))
        .map(|&id| {
            let mut outcome = run_one(id, repo, &options);
            outcome.detail = checks::redacted(&outcome.detail, &options);
            Row { id, outcome }
        })
        .collect()
}

/// The answer of a check that has its own rule for the registry kind `game`; `None` for every other check and kind.
fn run_game(id: &str, repo: &Path, options: &Options) -> Option<io::Result<Outcome>> {
    if !matches!(
        id,
        "brand-kit" | "workflows" | "agent-integration" | "docs-site"
    ) || (id == "docs-site" && options.offline)
    {
        return None;
    }
    match checks_game::is_game(repo, options.registry.as_deref()) {
        Ok(true) => {}
        Ok(false) => return None,
        Err(error) => return Some(Err(error)),
    }
    let live = checks_remote::LiveRemote;
    Some(match id {
        "brand-kit" => checks_game::brand_kit(repo),
        "workflows" => checks_game::game_workflows(repo),
        "agent-integration" => checks_game::game_agent_integration(repo),
        _ => checks_game::game_site(repo, options.remote.as_deref().unwrap_or(&live)),
    })
}

fn run_one(id: &str, repo: &Path, options: &Options) -> Outcome {
    if let Some(result) = run_game(id, repo, options) {
        return result
            .unwrap_or_else(|error| Outcome::unknown(format!("could not check: {error}")));
    }
    let result = match id {
        "history-secrets" => secrets::history_secrets(repo, options),
        "names" => checks_files::names(repo),
        "package-names" => checks_files::package_names(repo),
        "agents-disclosure" => checks_files::agents_disclosure(repo),
        "brand-kit" => checks_files::brand_kit(repo),
        "architecture-docs" => checks_files::architecture_docs(repo),
        "dossier" => checks_files::dossier(repo),
        "readme-current" => checks_files::readme_current(repo),
        "workflows" => checks_files::workflows(repo),
        "agent-entry" => checks_files::agent_entry(repo),
        "backlog-files" => checks_files::backlog_files(repo),
        "agent-integration" => checks_files::agent_integration(repo),
        "ai-disclosure" => checks_files::ai_disclosure(repo),
        "private-paths" => checks::private_paths(repo, options),
        "client-names" => checks_history::client_names(repo, options),
        "emails" => checks::emails(repo, options),
        "license-readme" => checks::license_readme(repo),
        "licensing" => checks_licensing::licensing(repo),
        "self-hosted" => self_hosted(repo, options),
        _ => match checks_remote::run(id, repo, options) {
            Some(result) => result,
            None => return Outcome::unknown("not ported yet"),
        },
    };
    result.unwrap_or_else(|error: io::Error| Outcome::unknown(format!("could not check: {error}")))
}

/// `self-hosted`, which reads a called workflow from GitHub unless the run keeps off the network.
fn self_hosted(repo: &Path, options: &Options) -> io::Result<Outcome> {
    let live = checks_remote::LiveRemote;
    let remote: &dyn checks_remote::Remote = options.remote.as_deref().unwrap_or(&live);
    let network = !(options.offline || options.quick);
    runners::self_hosted_with(repo, network.then_some(remote))
}

/// The overall verdict word and the exit code (1 on any fail, 2 on any unknown, else 0).
#[must_use]
pub fn verdict(rows: &[Row]) -> (&'static str, u8) {
    if rows.iter().any(|row| row.outcome.state == State::Fail) {
        ("FAIL", 1)
    } else if rows.iter().any(|row| row.outcome.state == State::Unknown) {
        ("UNKNOWN", 2)
    } else {
        ("READY", 0)
    }
}

/// One output line: state, id and detail in aligned columns, no trailing space.
#[must_use]
pub fn render(row: &Row) -> String {
    format!(
        "{:7} {:18} {}",
        row.outcome.state, row.id, row.outcome.detail
    )
    .trim_end()
    .to_owned()
}
