//! `history-secrets`: gitleaks over the history of the clone and of every ref of `origin`'s mirror.
//!
//! Each history is read with gitleaks' default rules and none of the checked repo's settings. A finding that the
//! repo's own `.gitleaks.toml`, `.gitleaksignore` or a `gitleaks:allow` comment hides is `unknown` ("silenced by the
//! repo"), never a pass; rules the repo adds still count.
//!
//! gitleaks facts (8.30): it always reads `.gitleaksignore` of the folder it scans, whatever `--gitleaks-ignore-path`
//! says, and git leaves files that a checked-out `.gitattributes` marks `-diff` out of the patches. So the target is
//! the git directory, which holds neither.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::checks::shown;
use crate::scan::{Mirrored, as_stdin, is_shallow, mirror_of, read_git};
use crate::{Options, Outcome};

/// gitleaks' own rules and nothing else.
const DEFAULT_RULES: &str = "[extend]\nuseDefault = true\n";

/// Whose settings a gitleaks run follows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settings {
    Default,
    Repo,
}

/// What gitleaks reads.
enum Source {
    /// The patches of every ref of this git directory.
    Patches(PathBuf),
    /// This text: the commit and tag messages, which `gitleaks git` does not read.
    Messages(String),
}

/// Why a run gave no answer; an I/O error ends the check as `unknown` too.
enum Stop {
    Io(io::Error),
    Tool(Outcome),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

struct Gitleaks<'a> {
    program: &'a Path,
    repo: &'a Path,
    /// Holds the default rules and the report, and no `.gitleaksignore`.
    folder: tempfile::TempDir,
}

impl Gitleaks<'_> {
    fn rules(&self) -> PathBuf {
        self.folder.path().join("rules.toml")
    }

    fn report(&self) -> PathBuf {
        self.folder.path().join("report.json")
    }

    fn own_rules(&self) -> Option<PathBuf> {
        Some(self.repo.join(".gitleaks.toml")).filter(|path| path.is_file())
    }

    /// Whether gitleaks finds something in `source` under `settings`.
    fn finds(&self, source: &Source, settings: Settings) -> Result<bool, Stop> {
        let mut command = Command::new(self.program);
        command.current_dir(self.repo);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                command.env_remove(key);
            }
        }
        command.env("GIT_NO_REPLACE_OBJECTS", "1");
        match source {
            Source::Patches(folder) => {
                // Attributes from an empty tree: some git versions read those of HEAD in a bare repo.
                let none = read_git(folder, &["hash-object", "-t", "tree", "--stdin"], Some(""))?;
                command.env("GIT_ATTR_SOURCE", none.trim()).arg("git");
            }
            Source::Messages(text) => {
                command.stdin(as_stdin(text)?).arg("stdin");
            }
        }
        command.args(["--redact", "--no-banner", "--exit-code", "1"]);
        match settings {
            Settings::Default => {
                command
                    .arg("--config")
                    .arg(self.rules())
                    .arg("--gitleaks-ignore-path")
                    .arg(self.folder.path())
                    .args(["--ignore-gitleaks-allow", "--report-format", "json"])
                    .arg("--report-path")
                    .arg(self.report());
            }
            Settings::Repo => {
                command
                    .arg("--config")
                    .arg(self.own_rules().unwrap_or_else(|| self.rules()))
                    .arg("--gitleaks-ignore-path")
                    .arg(self.repo);
            }
        }
        if let Source::Patches(folder) = source {
            command.arg(folder);
        }
        let done = match command.output() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(Stop::Tool(Outcome::unknown("gitleaks is not installed")));
            }
            done => done?,
        };
        match done.status.code() {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            code => Err(Stop::Tool(Outcome::unknown(code.map_or_else(
                || "gitleaks was stopped by a signal".to_owned(),
                |code| format!("gitleaks exited {code}"),
            )))),
        }
    }

    /// Where the last default-rules run found something: commit, place and rule, never the value.
    fn places(&self) -> Vec<String> {
        let findings = fs::read_to_string(self.report())
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok())
            .unwrap_or_default();
        findings
            .iter()
            .map(|finding| {
                let text = |key: &str| finding.get(key).and_then(Value::as_str).unwrap_or_default();
                let line = finding.get("StartLine").and_then(Value::as_u64);
                let line = line.unwrap_or_default();
                let commit: String = text("Commit").chars().take(8).collect();
                match text("File") {
                    "" => format!("a commit or tag message ({})", text("RuleID")),
                    file => format!("{commit} {file}:{line} ({})", text("RuleID")),
                }
            })
            .collect()
    }

    /// Whether `source` holds a finding that counts; one that only the repo's settings hide goes to `silenced`.
    fn leaks(&self, source: &Source, silenced: &mut BTreeSet<String>) -> Result<bool, Stop> {
        let found = self.finds(source, Settings::Default)?;
        if !found && self.own_rules().is_none() {
            return Ok(false);
        }
        if self.finds(source, Settings::Repo)? {
            return Ok(true);
        }
        if found {
            let places = self.places();
            if places.is_empty() {
                silenced.insert("a place gitleaks did not report".to_owned());
            }
            silenced.extend(places);
        }
        Ok(false)
    }
}

/// Every commit and tag message of `repo`.
fn messages(repo: &Path) -> io::Result<String> {
    let mut text = read_git(repo, &["log", "--all", "--format=%B"], None)?;
    text.push_str(&read_git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)%0a%(contents)",
            "refs/tags",
        ],
        None,
    )?);
    Ok(text)
}

/// `history-secrets` with the `gitleaks` on the `PATH`.
pub fn history_secrets(repo: &Path, options: &Options) -> io::Result<Outcome> {
    history_secrets_with(repo, options, Path::new("gitleaks"))
}

/// [`history_secrets`] with the gitleaks program named (a test passes a fake).
pub fn history_secrets_with(repo: &Path, options: &Options, program: &Path) -> io::Result<Outcome> {
    match judge(repo, options, program) {
        Ok(outcome) | Err(Stop::Tool(outcome)) => Ok(outcome),
        Err(Stop::Io(error)) => Err(error),
    }
}

fn judge(repo: &Path, options: &Options, program: &Path) -> Result<Outcome, Stop> {
    let gitleaks = Gitleaks {
        program,
        repo,
        folder: tempfile::tempdir()?,
    };
    fs::write(gitleaks.rules(), DEFAULT_RULES)?;
    let mut silenced = BTreeSet::new();
    let own = read_git(
        repo,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        None,
    )?;
    let own = PathBuf::from(own.trim_end_matches('\n'));
    if gitleaks.leaks(&Source::Patches(own), &mut silenced)? {
        return Ok(Outcome::fail(
            "gitleaks found a secret in the history: run `gitleaks git --redact -v .git` in the clone",
        ));
    }
    if gitleaks.leaks(&Source::Messages(messages(repo)?), &mut silenced)? {
        return Ok(Outcome::fail(
            "gitleaks found a secret in a commit or tag message",
        ));
    }
    let mut gaps = Vec::new();
    if is_shallow(repo)? {
        gaps.push("shallow clone: the older history is not here".to_owned());
    }
    match &*mirror_of(repo, options)? {
        Mirrored::NoOrigin => {}
        Mirrored::Offline => gaps.push("origin's other refs not read (--offline)".to_owned()),
        Mirrored::Failed => gaps.push("origin could not be mirrored".to_owned()),
        Mirrored::At(folder) => {
            let mirror = folder.path().join("mirror.git");
            let messages = Source::Messages(messages(&mirror)?);
            if gitleaks.leaks(&Source::Patches(mirror), &mut silenced)?
                || gitleaks.leaks(&messages, &mut silenced)?
            {
                return Ok(Outcome::fail(
                    "gitleaks found a secret on origin only (a pull ref?): run `gitleaks git --redact -v` in a \
                     mirror clone",
                ));
            }
        }
    }
    let mut notes = Vec::new();
    if !silenced.is_empty() {
        let places: Vec<String> = silenced.into_iter().collect();
        notes.push(format!(
            "{} finding(s) silenced by the repo's own gitleaks settings, read each: {}",
            places.len(),
            shown(&places)
        ));
    }
    if !gaps.is_empty() {
        notes.push(format!("nothing else found, but {}", gaps.join("; ")));
    }
    Ok(if notes.is_empty() {
        Outcome::ok("no finding in the history's patches, commit and tag messages, nor on origin")
    } else {
        Outcome::unknown(notes.join("; "))
    })
}
