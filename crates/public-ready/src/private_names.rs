//! `private-names`: find listed private names in a repo's files, history or staged changes.
//!
//! The list comes only from the `--deny-list FILE` input (TOML, kept out of git):
//!
//! ```toml
//! names = ["Some Client"]                # matched case-insensitively, as whole words
//! patterns = ['acme-[a-z]+']             # regular expressions, case-insensitive; look-around works
//! [exceptions]
//! "infra/services.yaml" = ["Some Client"] # that file may hold that entry
//! ```
//!
//! A name is never printed: a hit shows its rule as `rule#N` (names first, then patterns, from 1), so a report can be
//! pasted into a public place. Errors leave out git's own messages and the list's lines for the same reason.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use regex::{Regex, RegexBuilder};

/// Largest tracked file `tree` reads, in bytes.
const MAX_FILE: u64 = 2_000_000;

enum Rule {
    /// A `names` entry: a match inside a longer word does not count.
    Name(Regex),
    /// A `patterns` entry; look-around and backreferences work.
    Pattern(Box<fancy_regex::Regex>),
}

impl Rule {
    fn matches(&self, line: &str) -> bool {
        let regex = match self {
            // A pattern that gives up (backtrack limit) counts as a hit: unknown is never a pass.
            Self::Pattern(regex) => return regex.is_match(line).unwrap_or(true),
            Self::Name(regex) => regex,
        };
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let mut at = 0;
        while let Some(found) = regex.find_at(line, at) {
            let before = line
                .get(..found.start())
                .and_then(|s| s.chars().next_back());
            let after = line.get(found.end()..).and_then(|s| s.chars().next());
            if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
                return true;
            }
            // A later match may overlap this one, so step one character and not past the match.
            let first = line.get(found.start()..).and_then(|s| s.chars().next());
            at = found.start() + first.map_or(1, char::len_utf8);
            if at > line.len() {
                break;
            }
        }
        false
    }
}

/// The dotted capital I and the dotless i count as `i`; the regex engine's case folding leaves them apart.
fn folded(text: &str) -> Cow<'_, str> {
    if text.contains(['\u{130}', '\u{131}']) {
        Cow::Owned(text.replace(['\u{130}', '\u{131}'], "i"))
    } else {
        Cow::Borrowed(text)
    }
}

/// A compiled deny-list.
pub struct DenyList {
    rules: Vec<Rule>,
    /// File name to the rule numbers its content may hold.
    exceptions: BTreeMap<String, BTreeSet<usize>>,
}

impl std::fmt::Debug for DenyList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The rules hold the private names.
        f.debug_struct("DenyList")
            .field("rules", &self.rules.len())
            .finish_non_exhaustive()
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn strings(value: Option<&toml::Value>, key: &str) -> io::Result<Vec<String>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let wrong = || {
        invalid(format!(
            "deny-list: {key} must be a list of non-empty strings"
        ))
    };
    value
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(wrong)
        })
        .collect()
}

/// The error names the rule, never its text.
fn broken(number: usize) -> io::Error {
    invalid(format!("deny-list: rule#{number} does not compile"))
}

fn name_rule(name: &str, number: usize) -> io::Result<Rule> {
    RegexBuilder::new(&regex::escape(&folded(name)))
        .case_insensitive(true)
        .build()
        .map(Rule::Name)
        .map_err(|_error| broken(number))
}

fn pattern_rule(pattern: &str, number: usize) -> io::Result<Rule> {
    fancy_regex::RegexBuilder::new(&folded(pattern))
        .case_insensitive(true)
        .build()
        .map(|regex| Rule::Pattern(Box::new(regex)))
        .map_err(|_error| broken(number))
}

impl DenyList {
    /// Parse the TOML text of a deny-list; an empty list is an error, not a pass.
    pub fn parse(text: &str) -> io::Result<Self> {
        let table: toml::Table = text
            .parse()
            .map_err(|_error| invalid("deny-list is not valid TOML"))?;
        if table
            .keys()
            .any(|key| !matches!(key.as_str(), "names" | "patterns" | "exceptions"))
        {
            return Err(invalid(
                "deny-list: only names, patterns and exceptions are keys",
            ));
        }
        let names = strings(table.get("names"), "names")?;
        let patterns = strings(table.get("patterns"), "patterns")?;
        if names.is_empty() && patterns.is_empty() {
            return Err(invalid("deny-list has no names or patterns"));
        }
        let mut rules = Vec::new();
        for name in &names {
            rules.push(name_rule(name, rules.len() + 1)?);
        }
        for pattern in &patterns {
            rules.push(pattern_rule(pattern, rules.len() + 1)?);
        }
        let entries: Vec<String> = names
            .iter()
            .chain(&patterns)
            .map(|entry| entry.to_lowercase())
            .collect();
        let mut exceptions = BTreeMap::new();
        if let Some(value) = table.get("exceptions") {
            let files = value
                .as_table()
                .ok_or_else(|| invalid("deny-list: exceptions must be a table"))?;
            for (file, listed) in files {
                let allowed: HashSet<String> = strings(Some(listed), "an exceptions entry")?
                    .iter()
                    .map(|entry| entry.to_lowercase())
                    .collect();
                let numbers = (1..)
                    .zip(&entries)
                    .filter(|(_, entry)| allowed.contains(*entry))
                    .map(|(number, _)| number)
                    .collect();
                exceptions.insert(file.clone(), numbers);
            }
        }
        Ok(Self { rules, exceptions })
    }

    /// Read and parse the file.
    pub fn read(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("cannot read the deny-list {}: {error}", path.display()),
            )
        })?;
        Self::parse(&text)
    }

    /// The number of rules, at least one.
    #[must_use]
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    fn allowed(&self, file: &str) -> BTreeSet<usize> {
        self.exceptions.get(file).cloned().unwrap_or_default()
    }

    /// The numbers of the rules that match one line.
    fn line_hits(&self, line: &str) -> Vec<usize> {
        let line = folded(line);
        (1..)
            .zip(&self.rules)
            .filter(|(_, rule)| rule.matches(&line))
            .map(|(number, _)| number)
            .collect()
    }

    /// `(line number, rule number)` for each rule that matches a line of `text`.
    #[must_use]
    pub fn scan(&self, text: &str) -> Vec<(usize, usize)> {
        (1..)
            .zip(text.lines())
            .flat_map(|(number, line)| {
                self.line_hits(line)
                    .into_iter()
                    .map(move |rule| (number, rule))
            })
            .collect()
    }
}

/// A `git` command in `repo`. The `GIT_*` variables are dropped, so a hook's `GIT_DIR` cannot point git at another
/// repository; `staged` keeps `GIT_INDEX_FILE`, because a partial commit names its index there.
fn git_command(repo: &Path, args: &[&str], keep_index: bool) -> Command {
    let mut command = Command::new("git");
    command.args(args).current_dir(repo);
    let inherited: Vec<OsString> = std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| key.to_string_lossy().starts_with("GIT_"))
        .filter(|key| !(keep_index && key == "GIT_INDEX_FILE"))
        .collect();
    for key in inherited {
        command.env_remove(key);
    }
    command.env("GIT_NO_REPLACE_OBJECTS", "1");
    command
}

fn git_failed(args: &[&str], code: Option<i32>) -> io::Error {
    let sub = args.first().copied().unwrap_or_default();
    let code = code.map_or_else(|| "signal".to_owned(), |code| code.to_string());
    io::Error::other(format!(
        "git {sub} failed (exit {code}); run it by hand to see why"
    ))
}

fn git(repo: &Path, args: &[&str], keep_index: bool) -> io::Result<String> {
    let output = git_command(repo, args, keep_index).output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(git_failed(args, output.status.code()))
    }
}

/// Which tracked files `tree` reads and what they may hold.
#[derive(Clone, Debug, Default)]
pub struct TreeOptions {
    /// Read only these files; each maps to its new name when renamed (else empty), and the exceptions of both apply.
    pub only: Option<BTreeMap<String, String>>,
    /// Drop the content hits the deny-list's `exceptions` allow.
    pub apply_exceptions: bool,
}

/// Hits in the tracked files of the checked-out tree, the file names themselves included.
pub fn tree_hits(repo: &Path, deny: &DenyList, options: &TreeOptions) -> io::Result<Vec<String>> {
    let listing = git(repo, &["ls-files", "-z"], false)?;
    let mut hits = Vec::new();
    for name in listing.split('\0').filter(|name| !name.is_empty()) {
        let renamed = options.only.as_ref().map(|only| only.get(name));
        if matches!(renamed, Some(None)) {
            continue;
        }
        let mut allowed = BTreeSet::new();
        if options.apply_exceptions {
            allowed = deny.allowed(name);
            if let Some(Some(renamed)) = renamed {
                allowed.extend(deny.allowed(renamed));
            }
        }
        hits.extend(
            deny.line_hits(name)
                .into_iter()
                .map(|rule| format!("{name}: path rule#{rule}")),
        );
        let path = repo.join(name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_FILE {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        hits.extend(
            deny.scan(&text)
                .into_iter()
                .filter(|(_, rule)| !allowed.contains(rule))
                .map(|(line, rule)| format!("{name}:{line}: rule#{rule}")),
        );
    }
    Ok(hits)
}

/// Commits (all refs) whose message or diff holds a hit: one `sha rule#N where` line each.
///
/// Matched here and not by `git log -G`: git takes POSIX expressions, which cannot express a whole-word name.
pub fn history_hits(repo: &Path, deny: &DenyList) -> io::Result<Vec<String>> {
    let mut hits = BTreeSet::new();
    // Local WIP saves (`refs/backup/`) are never pushed, so they do not change the verdict.
    let args = [
        "log",
        "--exclude=refs/backup/*",
        "--all",
        "-z",
        "--format=%h%n%B",
    ];
    let messages = git(repo, &args, false)?;
    for record in messages.split('\0') {
        let (sha, message) = record.split_once('\n').unwrap_or((record, ""));
        hits.extend(
            deny.scan(message)
                .into_iter()
                .map(|(_, rule)| format!("{sha} rule#{rule} message")),
        );
    }
    diff_hits(repo, deny, &mut hits)?;
    Ok(hits.into_iter().collect())
}

/// Add the hits in every added and removed line of every ref; streamed, a whole history's patches are large.
fn diff_hits(repo: &Path, deny: &DenyList, hits: &mut BTreeSet<String>) -> io::Result<()> {
    let args = [
        "log",
        "--exclude=refs/backup/*",
        "--all",
        "--diff-merges=first-parent",
        "-p",
        "-U0",
        "--text",
        "--no-ext-diff",
        "--no-textconv",
        "--no-show-signature",
        "--format=%x01%h",
    ];
    let mut child = git_command(repo, &args, false)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("git log has no output pipe"))?;
    let (mut sha, mut in_hunk) = (String::new(), false);
    for line in BufReader::new(stdout).split(b'\n') {
        let line = line?;
        let line = String::from_utf8_lossy(&line);
        if let Some(found) = line.strip_prefix('\u{1}') {
            found.clone_into(&mut sha);
            in_hunk = false;
        } else if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk && let Some(changed) = line.strip_prefix(['+', '-']) {
            hits.extend(
                deny.line_hits(changed)
                    .into_iter()
                    .map(|rule| format!("{sha} rule#{rule} diff")),
            );
        }
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(git_failed(&args, status.code()))
    }
}

/// Hits in the staged added lines and staged file names. A line or file that `base` already holds is not new, so
/// merging the base branch never flags its own lines.
pub fn staged_hits(repo: &Path, deny: &DenyList, base: &str) -> io::Result<Vec<String>> {
    let list = ["diff", "--cached", "--name-only", "--diff-filter=AMR", "-z"];
    let listing = git(repo, &list, true)?;
    let mut hits = Vec::new();
    for name in listing.split('\0').filter(|name| !name.is_empty()) {
        let shown = git_command(repo, &["show", &format!("{base}:{name}")], true).output()?;
        let published = if shown.status.success() {
            String::from_utf8_lossy(&shown.stdout).into_owned()
        } else {
            hits.extend(
                deny.line_hits(name)
                    .into_iter()
                    .map(|rule| format!("{name}: path rule#{rule}")),
            );
            String::new()
        };
        let published: HashSet<&str> = published.split('\n').collect();
        let allowed = deny.allowed(name);
        let pathspec = format!(":(top,literal){name}");
        let args = [
            "diff",
            "--cached",
            "-U0",
            "--no-ext-diff",
            "--no-textconv",
            "--",
            &pathspec,
        ];
        let diff = git(repo, &args, true)?;
        let added = diff
            .split('\n')
            .skip_while(|line| !line.starts_with("@@"))
            .filter_map(|line| line.strip_prefix('+'))
            .filter(|line| !published.contains(line));
        for line in added {
            hits.extend(
                deny.line_hits(line)
                    .into_iter()
                    .filter(|rule| !allowed.contains(rule))
                    .map(|rule| format!("{name}: added line rule#{rule}")),
            );
        }
    }
    Ok(hits)
}
