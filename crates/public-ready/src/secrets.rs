//! `history-secrets`: gitleaks over everything the clone and every ref of `origin`'s mirror would publish.
//!
//! gitleaks reads the text of every file version, message, identity and name that [`crate::scan`] collects, under
//! names that say nothing, so no skip list of paths applies; its own reading of the patches adds the rules that look
//! at a file's name. Both use its default rules and none of the checked repo's settings. A finding that the repo's
//! own `.gitleaks.toml`, `.gitleaksignore` or a `gitleaks:allow` comment hides is `unknown` ("silenced by the repo"),
//! never a pass; rules the repo adds still count. Only the `--accepted` list, kept outside the repo, drops a finding.
//!
//! gitleaks facts (8.30): `gitleaks git` leaves out binary files, merge commits, lock files and names. It always reads
//! `.gitleaksignore` of the folder it scans, whatever `--gitleaks-ignore-path` says, and git leaves files that a
//! checked-out `.gitattributes` marks `-diff` out of the patches, so the target is the git directory. A config that
//! does not load exits 1, so a finding gets an exit code of its own. Any
//! warning of git ends `gitleaks git` early with exit 0 and an `ERR` line. `gitleaks dir` and `stdin` read a file in parts
//! of 100 to 125 KB and miss a key that lies across a border, so each file it gets is smaller, and longer texts are cut
//! into pieces that overlap. Under the repo's settings, messages, identities and names go through `gitleaks stdin` so
//! its path allowlists cannot match a temporary file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::accepted::Exact;
use crate::checks::is_lock_file;
use crate::git::{pattern, whole_history};
use crate::scan::{
    MetaLine, Mirrored, Opaque, as_stdin, is_shallow, mirror_of, opaque_gap, opaque_of, read_git,
    texts, tracked_read,
};
use crate::{Options, Outcome};

/// gitleaks' own rules and nothing else.
const DEFAULT_RULES: &str = "[extend]\nuseDefault = true\n";

/// The exit code asked of gitleaks for a finding.
const FOUND: i32 = 42;

/// The gap of a repo config gitleaks refuses.
const BAD_CONFIG: &str = "gitleaks does not run with the repo's .gitleaks.toml";

/// How much text one file for gitleaks holds, and how much is on disk before it is scanned.
const FILE_SIZE: usize = 90_000;
const BATCH_SIZE: usize = 128_000_000;

/// The longest piece of one text, and how much of it the next piece repeats at most (at least half of it).
const PIECE: usize = 80_000;
const OVERLAP: usize = 16_000;

/// Between two texts, and first in a file, so none is taken for a binary by its first bytes.
const PART: &str = "-\n";

/// Whose settings a gitleaks run follows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settings {
    Default,
    Repo,
}

/// What gitleaks reads.
enum Source<'a> {
    /// The patches of every ref of this git directory.
    Patches(&'a Path),
    /// The files of this folder.
    Files(&'a Path),
    /// Text on standard input, with no file path.
    Stdin(&'a str),
}

/// Why a run gave no answer; an I/O error ends the check as `unknown` too.
#[derive(Debug)]
enum Stop {
    Io(io::Error),
    Tool(Outcome),
    /// gitleaks does not run with the checked repo's config.
    RepoConfig,
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// One finding as gitleaks reports it, without the value.
struct Raw {
    commit: String,
    file: String,
    line: usize,
    rule: String,
    fingerprint: String,
}

/// The start of the SHA-256 of `value`: enough to tell two values apart, and not the value.
fn fingerprint(value: &str) -> String {
    let sum = Sha256::digest(value.as_bytes());
    sum.iter()
        .take(8)
        .fold(String::new(), |text, byte| format!("{text}{byte:02x}"))
}

/// One finding: what an entry of the accepted list would name, and where a person finds it.
struct Finding {
    /// The object is the commit and path when git does not know its id.
    exact: Exact,
    /// The commit and path, or what the text is.
    place: String,
    /// The paths the object had; for a file name that path, empty for a message, an identity or a ref name.
    paths: Vec<String>,
}

/// The findings of one history.
#[derive(Default)]
struct Found {
    /// What counts.
    loud: Vec<Finding>,
    /// What only the repo's own settings hide.
    silenced: Vec<Finding>,
    /// The repo's own config does not load, so nothing counts as silenced.
    bad_config: bool,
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

    /// What gitleaks finds in `source` under `settings`.
    fn find(&self, source: &Source<'_>, settings: Settings) -> Result<Vec<Raw>, Stop> {
        let mut command = Command::new(self.program);
        command.current_dir(self.repo);
        for (key, _) in std::env::vars_os() {
            let key = key.to_string_lossy();
            if key.starts_with("GIT_") || key.starts_with("GITLEAKS_") {
                command.env_remove(&*key);
            }
        }
        whole_history(&mut command);
        match source {
            Source::Patches(folder) => {
                // Attributes from an empty tree: some git versions read those of HEAD in a bare repo.
                let none = read_git(folder, &["hash-object", "-t", "tree", "--stdin"], Some(""))?;
                command.env("GIT_ATTR_SOURCE", none.trim()).arg("git");
            }
            Source::Files(_) => {
                command.arg("dir");
            }
            Source::Stdin(text) => {
                command.arg("stdin").stdin(as_stdin(text)?);
            }
        }
        if let Err(error) = fs::remove_file(self.report())
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        command
            .args(["--no-banner", "--no-color"])
            .args(["--report-format", "json"])
            .arg(format!("--exit-code={FOUND}"))
            .arg("--report-path")
            .arg(self.report());
        match settings {
            Settings::Default => {
                command
                    .arg("--config")
                    .arg(self.rules())
                    .arg("--gitleaks-ignore-path")
                    .arg(self.folder.path())
                    .arg("--ignore-gitleaks-allow");
            }
            Settings::Repo => {
                command
                    .arg("--config")
                    .arg(self.own_rules().unwrap_or_else(|| self.rules()))
                    .arg("--gitleaks-ignore-path")
                    .arg(self.repo);
            }
        }
        if let Source::Patches(folder) | Source::Files(folder) = source {
            command.arg(folder);
        }
        let done = match command.output() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(Stop::Tool(Outcome::unknown("gitleaks is not installed")));
            }
            done => done?,
        };
        let silent = !String::from_utf8_lossy(&done.stderr).contains(" ERR ");
        match done.status.code() {
            Some(0) if silent => Ok(Vec::new()),
            Some(0) => Err(Stop::Tool(Outcome::unknown(
                "gitleaks stopped before the end: git printed a warning",
            ))),
            Some(FOUND) => Ok(self.reported()),
            Some(1) if settings == Settings::Repo && self.own_rules().is_some() => {
                Err(Stop::RepoConfig)
            }
            code => Err(Stop::Tool(Outcome::unknown(code.map_or_else(
                || "gitleaks was stopped by a signal".to_owned(),
                |code| format!("gitleaks exited {code}"),
            )))),
        }
    }

    /// The findings of the last run; never empty, since it said there are some.
    fn reported(&self) -> Vec<Raw> {
        let findings = fs::read_to_string(self.report())
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<Value>>(&text).ok())
            .unwrap_or_default();
        let mut found: Vec<Raw> = findings
            .iter()
            .map(|finding| {
                let text = |key: &str| {
                    let text = finding.get(key).and_then(Value::as_str);
                    text.unwrap_or_default().to_owned()
                };
                let line = finding.get("StartLine").and_then(Value::as_u64);
                Raw {
                    commit: text("Commit"),
                    file: text("File"),
                    line: line
                        .and_then(|line| line.try_into().ok())
                        .unwrap_or_default(),
                    rule: text("RuleID"),
                    fingerprint: fingerprint(&text("Secret")),
                }
            })
            .collect();
        if found.is_empty() {
            found.push(Raw {
                commit: String::new(),
                file: "a place gitleaks did not report".to_owned(),
                line: 0,
                rule: "no rule".to_owned(),
                fingerprint: String::new(),
            });
        }
        found
    }

    /// The findings in the patches of `folder`.
    fn patches(&self, folder: &Path, settings: Settings) -> Result<Vec<Finding>, Stop> {
        Ok(self
            .find(&Source::Patches(folder), settings)?
            .into_iter()
            .map(|raw| {
                let at = format!("{}:{}", raw.commit, raw.file);
                let short: String = raw.commit.chars().take(8).collect();
                Finding {
                    exact: Exact {
                        object: full_id(folder, &at).unwrap_or(at),
                        finding: raw.rule,
                        place: format!("line {}", raw.line),
                        fingerprint: raw.fingerprint,
                    },
                    place: format!("{short} {}", raw.file),
                    paths: vec![raw.file],
                }
            })
            .collect())
    }

    /// Every text of the git directory `folder`: the findings in files and the lines outside files.
    fn texts(
        &self,
        folder: &Path,
        seen: &mut Seen,
        opaque: &mut Opaque,
    ) -> Result<(Vec<Finding>, Vec<MetaLine>), Stop> {
        let mut batch = Batch::new(self, Settings::Default)?;
        let read = texts(folder, &mut |id, places, text| {
            if seen.files.insert(id.to_owned()) {
                batch.file(id, places, text)
            } else {
                Ok(())
            }
        });
        if let Some(stop) = batch.stopped.take() {
            return Err(stop);
        }
        let (lines, unread) = read?;
        opaque.extend(unread);
        Ok((batch.finish()?, lines))
    }

    /// Findings in the metadata lines (messages, identities and names) under `settings`.
    fn meta(
        &self,
        folder: &Path,
        lines: &[MetaLine],
        settings: Settings,
    ) -> Result<Vec<Finding>, Stop> {
        let mut batch = Batch::new(self, settings)?;
        // The lines of one message are one text: a key can span them.
        let whole = |line: &MetaLine| line.what.ends_with("message");
        for part in lines.chunk_by(|a, b| whole(a) && a.at == b.at && a.what == b.what) {
            let Some(first) = part.first() else { continue };
            let text: String = part
                .iter()
                .flat_map(|line| [line.text.as_str(), "\n"])
                .collect();
            let paths = if first.what == "file name" {
                vec![first.text.clone()]
            } else {
                Vec::new()
            };
            // Two names at one commit are two places; the name itself may hold the key.
            let place = if whole(first) {
                Place::Message(first.what)
            } else {
                Place::Name(format!("{} {}", first.what, fingerprint(&first.text)))
            };
            batch.add(
                &first.at,
                format!("{} {}", first.at, first.what),
                place,
                paths,
                &text,
            )?;
        }
        let mut found = batch.finish()?;
        for finding in &mut found {
            if let Some(id) = full_id(folder, &finding.exact.object) {
                finding.exact.object = id;
            }
        }
        Ok(found)
    }

    /// Everything found in the git directory `folder`; `seen` is what was already read.
    fn history(&self, folder: &Path, seen: &mut Seen, opaque: &mut Opaque) -> Result<Found, Stop> {
        let (mut in_files, lines) = self.texts(folder, seen, opaque)?;
        let elsewhere = self.meta(folder, &lines, Settings::Default)?;
        let default = self.patches(folder, Settings::Default)?;
        let mut found = Found::default();
        // The same two readings with the repo's settings: what is gone there is what they hide.
        let mut own = None;
        if self.own_rules().is_some() || !default.is_empty() || !elsewhere.is_empty() {
            let patches = self.patches(folder, Settings::Repo);
            let both = patches.and_then(|patches| {
                let said = self.meta(folder, &lines, Settings::Repo)?;
                Ok((patches, said))
            });
            match both {
                Ok(both) => own = Some(both),
                Err(Stop::RepoConfig) => found.bad_config = true,
                Err(stop) => return Err(stop),
            }
        }
        let by_default = by_path(&default);
        // The patches add what the texts did not show; the same value there is the same finding.
        seen.values.extend(in_files.iter().map(value_of));
        in_files.extend(
            default
                .into_iter()
                .filter(|one| !seen.values.contains(&value_of(one))),
        );
        let mut secret_names: BTreeSet<String> = elsewhere
            .iter()
            .flat_map(|finding| finding.paths.clone())
            .collect();
        if let Some((patches, said)) = own {
            secret_names.extend(said.iter().flat_map(|finding| finding.paths.clone()));
            let by_repo = by_path(&patches);
            let hidden: BTreeSet<_> = by_default.difference(&by_repo).cloned().collect();
            for finding in in_files {
                let gone = finding
                    .paths
                    .iter()
                    .any(|path| hidden.contains(&(path.clone(), finding.exact.finding.clone())));
                found.add(finding, gone);
            }
            let kept: BTreeSet<_> = said.iter().map(value_of).collect();
            let mut default_elsewhere = BTreeSet::new();
            for finding in elsewhere {
                let value = value_of(&finding);
                let gone = !kept.contains(&value);
                default_elsewhere.insert(value);
                found.add(finding, gone);
            }
            // Rules the repo adds.
            found.loud.extend(
                said.into_iter()
                    .filter(|one| !default_elsewhere.contains(&value_of(one))),
            );
            found.loud.extend(
                patches
                    .into_iter()
                    .filter(|one| !seen.values.contains(&value_of(one))),
            );
        } else {
            found.loud.extend(in_files);
            found.loud.extend(elsewhere);
        }
        for finding in found.loud.iter_mut().chain(&mut found.silenced) {
            if finding.paths.iter().any(|path| secret_names.contains(path)) {
                "a file whose name holds a finding".clone_into(&mut finding.place);
            }
        }
        Ok(found)
    }
}

/// What the history of the clone already showed when that of `origin` is read.
#[derive(Default)]
struct Seen {
    /// The ids of the file versions.
    files: BTreeSet<String>,
    /// The values found in them, as [`value_of`] names them.
    values: BTreeSet<(String, String, String)>,
}

/// The object, rule and fingerprint of a finding, wherever in the object it is.
fn value_of(finding: &Finding) -> (String, String, String) {
    let Exact {
        object,
        finding,
        fingerprint,
        ..
    } = &finding.exact;
    (object.clone(), finding.clone(), fingerprint.clone())
}

impl Raw {
    /// This finding, when the object it is in is not known.
    fn nowhere(self) -> Exact {
        Exact {
            object: String::new(),
            finding: self.rule,
            place: String::new(),
            fingerprint: self.fingerprint,
        }
    }
}

impl Found {
    fn add(&mut self, finding: Finding, silenced: bool) {
        if silenced {
            self.silenced.push(finding);
        } else {
            self.loud.push(finding);
        }
    }

    /// What an entry of the accepted list can name here, silenced findings included.
    fn exact(&self) -> BTreeSet<Exact> {
        self.loud
            .iter()
            .chain(&self.silenced)
            .map(|finding| finding.exact.clone())
            .collect()
    }
}

/// Every path and rule of `found`.
fn by_path(found: &[Finding]) -> BTreeSet<(String, String)> {
    found
        .iter()
        .flat_map(|finding| {
            let rule = &finding.exact.finding;
            finding
                .paths
                .iter()
                .map(move |path| (path.clone(), rule.clone()))
        })
        .collect()
}

/// The full id of the object that `name` names.
fn full_id(folder: &Path, name: &str) -> Option<String> {
    let args = ["rev-parse", "-q", "--verify", "--end-of-options", name];
    let id = read_git(folder, &args, None).ok()?;
    Some(id.trim().to_owned()).filter(|id| !id.is_empty())
}

/// What a text is, for the place of a finding in it.
#[derive(Clone)]
enum Place {
    /// A file version.
    File,
    /// A message, of a commit or a tag.
    Message(&'static str),
    /// A name or an identity, with a fingerprint of the whole.
    Name(String),
}

/// Which object the lines of a file for gitleaks come from.
#[derive(Clone)]
struct Entry {
    /// The line before the text in that file, from 1.
    before: usize,
    /// The lines of the text before this piece of it.
    skipped: usize,
    object: String,
    /// The commit and path, or what the text is.
    place: String,
    within: Place,
    paths: Vec<String>,
}

/// The first piece of a text longer than [`PIECE`], and where the next one starts. Both borders are at the end of a line,
/// else of a word, when there is one near, so half a key is not taken for a key.
fn cut(text: &str) -> (&str, usize) {
    let near = |from: usize, to: usize, last: bool| {
        let (from, to) = (text.floor_char_boundary(from), text.floor_char_boundary(to));
        let part = text.get(from..to).unwrap_or_default();
        let find = |border: fn(char) -> bool| {
            let mut found = part.match_indices(border);
            if last {
                found.next_back()
            } else {
                found.next()
            }
        };
        find(|c| c == '\n')
            .or_else(|| find(char::is_whitespace))
            .map_or(if last { to } else { from }, |(at, border)| {
                from + at + border.len()
            })
    };
    let end = near(PIECE / 2, PIECE, true);
    let next = near(end - OVERLAP, end - OVERLAP / 2, false);
    (text.get(..end).unwrap_or(text), next)
}

fn entry_at(entries: &[Entry], line: usize) -> Option<&Entry> {
    let after = entries.partition_point(|entry| entry.before < line);
    entries.get(after.checked_sub(1)?)
}

fn finding(entry: Option<&Entry>, raw: Raw) -> Finding {
    match entry {
        Some(entry) => {
            let line = entry.skipped + raw.line - entry.before;
            let (place, within) = match &entry.within {
                Place::File => (format!("{}:{line}", entry.place), format!("line {line}")),
                Place::Message(what) => (entry.place.clone(), format!("{what} line {line}")),
                Place::Name(name) => (entry.place.clone(), name.clone()),
            };
            Finding {
                exact: Exact {
                    object: entry.object.clone(),
                    finding: raw.rule,
                    place: within,
                    fingerprint: raw.fingerprint,
                },
                place,
                paths: entry.paths.clone(),
            }
        }
        None => Finding {
            place: raw.file.clone(),
            exact: raw.nowhere(),
            paths: Vec::new(),
        },
    }
}

/// Texts cut into pieces that gitleaks scans together (as files, or on stdin under the repo's settings).
struct Batch<'a> {
    gitleaks: &'a Gitleaks<'a>,
    settings: Settings,
    folder: tempfile::TempDir,
    /// The checksums of a lock file, which look like keys.
    checksum: Regex,
    text: String,
    lines: usize,
    entries: Vec<Entry>,
    /// The entries of each file written.
    files: Vec<Vec<Entry>>,
    size: usize,
    found: Vec<Finding>,
    /// Why gitleaks gave no answer, kept where only an I/O error can be returned.
    stopped: Option<Stop>,
}

impl<'a> Batch<'a> {
    fn new(gitleaks: &'a Gitleaks<'a>, settings: Settings) -> io::Result<Self> {
        Ok(Self {
            gitleaks,
            settings,
            folder: tempfile::tempdir()?,
            checksum: pattern(
                r#"(?:\bsha(?:1|256|384|512)-|\bh1:)[A-Za-z0-9+/]{27,86}={0,2}|(?:"|\bsha256:)[0-9a-f]{64}\b"#,
            )?,
            text: String::new(),
            lines: 0,
            entries: Vec::new(),
            files: Vec::new(),
            size: 0,
            found: Vec::new(),
            stopped: None,
        })
    }

    /// One file version.
    fn file(&mut self, id: &str, places: &BTreeMap<String, String>, text: &str) -> io::Result<()> {
        let Some((path, commit)) = places.iter().next() else {
            return Ok(());
        };
        let locked = |path: &String| is_lock_file(path) || path.ends_with("go.sum");
        let paths = places.keys().cloned().collect();
        let place = format!("{commit} {path}");
        let done = if places.keys().all(locked) {
            let text = self.checksum.replace_all(text, "checksum").into_owned();
            self.add(id, place, Place::File, paths, &text)
        } else {
            self.add(id, place, Place::File, paths, text)
        };
        done.map_err(|stop| {
            self.stopped = Some(stop);
            io::Error::other("gitleaks gave no answer")
        })
    }

    fn add(
        &mut self,
        object: &str,
        place: String,
        within: Place,
        paths: Vec<String>,
        text: &str,
    ) -> Result<(), Stop> {
        let mut entry = Entry {
            before: 0,
            skipped: 0,
            object: object.to_owned(),
            place,
            within,
            paths,
        };
        let mut rest = text;
        while rest.len() > PIECE {
            let (piece, next) = cut(rest);
            self.put(entry.clone(), piece)?;
            let (gone, left) = rest.split_at(next);
            entry.skipped += gone.matches('\n').count();
            rest = left;
        }
        self.put(entry, rest)
    }

    /// One piece of a text, never across two files.
    fn put(&mut self, mut entry: Entry, piece: &str) -> Result<(), Stop> {
        if self.text.len() + piece.len() > FILE_SIZE {
            self.flush()?;
        }
        if self.size >= BATCH_SIZE {
            self.scan()?;
        }
        self.text.push_str(PART);
        self.lines += 1;
        entry.before = self.lines;
        self.entries.push(entry);
        self.text.push_str(piece);
        self.lines += piece.matches('\n').count();
        if !piece.ends_with('\n') {
            self.text.push('\n');
            self.lines += 1;
        }
        Ok(())
    }

    /// Write the current chunk to disk, or scan it on stdin when the repo's settings are active.
    ///
    /// Under `Settings::Repo`, scanning a temp file would let the repo's `[allowlist] paths` match
    /// the temp folder or file name and hide findings in messages, identities or names.
    fn flush(&mut self) -> Result<(), Stop> {
        if self.settings == Settings::Repo {
            if !self.entries.is_empty() {
                let source = Source::Stdin(&self.text);
                for raw in self.gitleaks.find(&source, self.settings)? {
                    let entry = entry_at(&self.entries, raw.line);
                    self.found.push(finding(entry, raw));
                }
            }
            self.text.clear();
            self.lines = 0;
            self.entries.clear();
            return Ok(());
        }
        let name = self.files.len().to_string();
        fs::write(self.folder.path().join(name), &self.text)?;
        self.size += self.text.len();
        self.text.clear();
        self.lines = 0;
        self.files.push(std::mem::take(&mut self.entries));
        Ok(())
    }

    /// Scan the files written, then drop them.
    fn scan(&mut self) -> Result<(), Stop> {
        if self.files.is_empty() {
            return Ok(());
        }
        let source = Source::Files(self.folder.path());
        for raw in self.gitleaks.find(&source, self.settings)? {
            let entry = Path::new(&raw.file)
                .file_name()
                .and_then(|name| name.to_str()?.parse::<usize>().ok())
                .and_then(|index| self.files.get(index))
                .and_then(|entries| entry_at(entries, raw.line));
            self.found.push(finding(entry, raw));
        }
        for index in 0..self.files.len() {
            fs::remove_file(self.folder.path().join(index.to_string()))?;
        }
        self.files.clear();
        self.size = 0;
        Ok(())
    }

    /// Scan what is left; every finding of this batch.
    fn finish(mut self) -> Result<Vec<Finding>, Stop> {
        self.flush()?;
        self.scan()?;
        Ok(self.found)
    }
}

/// `history-secrets` with the `gitleaks` on the `PATH`.
pub fn history_secrets(repo: &Path, options: &Options) -> io::Result<Outcome> {
    history_secrets_with(repo, options, Path::new("gitleaks"))
}

/// [`history_secrets`] with the gitleaks program named (a test passes a fake).
pub fn history_secrets_with(repo: &Path, options: &Options, program: &Path) -> io::Result<Outcome> {
    match judge(repo, options, program) {
        Ok(outcome) | Err(Stop::Tool(outcome)) => Ok(outcome),
        Err(Stop::RepoConfig) => Ok(Outcome::unknown(BAD_CONFIG)),
        Err(Stop::Io(error)) => Err(error),
    }
}

/// Every finding a person has not accepted, with all that an entry for it needs; never the value.
fn listed(found: Vec<Finding>, options: &Options) -> Vec<String> {
    let left: BTreeMap<Exact, String> = found
        .into_iter()
        .filter(|finding| !options.accepted.holds(&finding.exact))
        .map(|finding| (finding.exact, finding.place))
        .collect();
    left.into_iter()
        .map(|(exact, place)| {
            let Exact {
                object,
                finding,
                place: within,
                fingerprint,
            } = exact;
            format!(
                "{place} ({finding}, object {object}, place {within}, fingerprint {fingerprint})"
            )
        })
        .collect()
}

fn judge(repo: &Path, options: &Options, program: &Path) -> Result<Outcome, Stop> {
    let gitleaks = Gitleaks {
        program,
        repo,
        folder: tempfile::tempdir()?,
    };
    fs::write(gitleaks.rules(), DEFAULT_RULES)?;
    let mut seen = Seen::default();
    let mut opaque = Opaque::new();
    let own = read_git(
        repo,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        None,
    )?;
    let own = PathBuf::from(own.trim_end_matches('\n'));
    let mut found = gitleaks.history(&own, &mut seen, &mut opaque)?;
    let mut matched = found.exact();
    let loud = listed(std::mem::take(&mut found.loud), options);
    if !loud.is_empty() {
        return Ok(Outcome::fail(format!(
            "gitleaks found a secret in the history: {}",
            loud.join(", ")
        )));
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
            let there = gitleaks.history(&mirror, &mut seen, &mut opaque)?;
            matched.extend(there.exact());
            let loud = listed(there.loud, options);
            if !loud.is_empty() {
                return Ok(Outcome::fail(format!(
                    "gitleaks found a secret on origin only (a pull ref?): {}",
                    loud.join(", ")
                )));
            }
            found.silenced.extend(there.silenced);
            found.bad_config |= there.bad_config;
        }
    }
    if found.bad_config {
        gaps.push(BAD_CONFIG.to_owned());
    }
    // Every gap so far hides findings: then no entry can be called unused.
    let unused = if gaps.is_empty() {
        unused_entries(repo, options, &matched, &opaque)?
    } else {
        None
    };
    gaps.extend(opaque_gap(&opaque, &options.accepted));
    let mut notes = Vec::new();
    let silenced = listed(found.silenced, options);
    if !silenced.is_empty() {
        notes.push(format!(
            "{} finding(s) silenced by the repo's own gitleaks settings, read each: {}",
            silenced.len(),
            silenced.join(", ")
        ));
    }
    if !gaps.is_empty() {
        notes.push(format!("nothing else found, but {}", gaps.join("; ")));
    }
    let mut outcome = if notes.is_empty() {
        Outcome::ok("no finding in any file version, message, identity or name, nor on origin")
    } else {
        Outcome::unknown(notes.join("; "))
    };
    // A warning: the state stays what the findings and gaps make it.
    if let Some(unused) = unused {
        outcome.detail = format!("{}; {unused}", outcome.detail);
    }
    Ok(outcome)
}

/// What to say about the entries of the accepted list that match nothing, when there are some.
fn unused_entries(
    repo: &Path,
    options: &Options,
    matched: &BTreeSet<Exact>,
    opaque: &Opaque,
) -> io::Result<Option<String>> {
    // The other history checks also read the files of the index, which may not be committed yet.
    let index = opaque_of(repo, &tracked_read(repo)?.0)?;
    let unread = opaque.keys().chain(index.keys()).collect();
    let numbers: Vec<String> = options
        .accepted
        .unused(matched, &unread)
        .iter()
        .map(ToString::to_string)
        .collect();
    Ok((!numbers.is_empty()).then(|| {
        format!(
            "skip-unused: {} --accepted entry(s) match nothing, remove them: number {}",
            numbers.len(),
            numbers.join(", ")
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::{Batch, Entry, Gitleaks, Path, Place, Settings};

    #[test]
    fn empty_piece_counts_the_line_it_writes() {
        let folder = tempfile::tempdir().expect("tempdir");
        let gitleaks = Gitleaks {
            program: Path::new("gitleaks"),
            repo: folder.path(),
            folder: tempfile::tempdir().expect("tempdir"),
        };
        let mut batch = Batch::new(&gitleaks, Settings::Default).expect("batch");
        let entry = |name: &str| Entry {
            before: 0,
            skipped: 0,
            object: name.to_owned(),
            place: name.to_owned(),
            within: Place::File,
            paths: vec![name.to_owned()],
        };
        batch.put(entry("empty.txt"), "").expect("put empty");
        batch.put(entry("next.txt"), "a\nb").expect("put next");
        assert_eq!(batch.lines, batch.text.matches('\n').count());
        // Line 1: PART, line 2: blank line for empty.txt, line 3: PART, line 4: "a".
        assert_eq!(batch.entries[1].before, 3);
    }
}
