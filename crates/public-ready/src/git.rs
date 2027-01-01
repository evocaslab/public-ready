//! What the checks read from a clone: tracked text files, commit identities and the origin slug.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output};

use regex::Regex;

/// Largest tracked file a check reads, in bytes.
pub const MAX_FILE: u64 = 1_000_000;

/// A tracked text file: its path in the repo and its content.
#[derive(Clone, Debug)]
pub struct TrackedFile {
    /// Path relative to the repo root, as `git ls-files` prints it.
    pub name: String,
    /// The file's UTF-8 text.
    pub text: String,
    /// Why `text` is not all that the file holds (`compressed`, `LFS pointer`).
    pub opaque: Option<&'static str>,
}

/// Run `git` in `repo` with the hook variables removed (a hook exports its own repository), return stdout.
///
/// The exit status is not read: an empty repo makes `git log` fail and print nothing, which the checks treat as
/// "no commits".
pub fn git(repo: &Path, args: &[&str]) -> io::Result<String> {
    let output = git_output(repo, args)?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Run `git` in `repo` with the hook variables removed, return the whole output (status, stdout, stderr).
pub fn git_output(repo: &Path, args: &[&str]) -> io::Result<Output> {
    let mut command = Command::new("git");
    command.args(args).current_dir(repo);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    whole_history(&mut command);
    command.output()
}

/// Make `command` read the history as it is pushed: no replace refs and no `info/grafts` of this clone.
///
/// The graft file named must not exist: git prints a hint for one that does, even an empty one.
pub(crate) fn whole_history(command: &mut Command) {
    command
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_GRAFT_FILE", "/nonexistent/grafts");
}

/// `git ls-files -z`; a folder git cannot list (not a repo) is an error, never an empty tree.
fn listing(repo: &Path) -> io::Result<String> {
    let output = git_output(repo, &["ls-files", "-z"])?;
    if !output.status.success() {
        return Err(io::Error::other(
            "git ls-files failed: is this folder a git repo?",
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Every tracked path, in `git ls-files` order.
pub fn tracked_names(repo: &Path) -> io::Result<Vec<String>> {
    Ok(listing(repo)?
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Every tracked regular text file under 1 MB (symlinks, binary and unreadable files are skipped).
pub fn tracked_text(repo: &Path) -> io::Result<Vec<TrackedFile>> {
    let listed = listing(repo)?;
    let mut found = Vec::new();
    for name in listed.split('\0').filter(|name| !name.is_empty()) {
        let Ok(meta) = fs::symlink_metadata(repo.join(name)) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_FILE {
            continue;
        }
        if let Ok(text) = fs::read_to_string(repo.join(name)) {
            found.push(TrackedFile {
                name: name.to_owned(),
                text,
                opaque: None,
            });
        }
    }
    Ok(found)
}

/// The last component of `path` as text, or an empty string for a path with none (`/`).
#[must_use]
pub fn base_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// `path:line` of every line in `files` where `pattern` matches.
#[must_use]
pub fn lines_matching(files: &[TrackedFile], pattern: &Regex) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            file.text
                .lines()
                .enumerate()
                .filter(|(_, line)| pattern.is_match(line))
                .map(|(index, _)| format!("{}:{}", file.name, index + 1))
        })
        .collect()
}

/// E-mail domains (lower case) of every author and committer in what goes public: local branches, tags and `origin`.
///
/// Other remotes are left out: a clone may keep a private remote such as `history` (the old history after a
/// fresh-repo swap), whose commits never reach the public repo. An identity with no `@` counts as `(none)`.
pub fn identity_domains(repo: &Path) -> io::Result<BTreeSet<String>> {
    let out = git(
        repo,
        &[
            "log",
            "--branches",
            "--tags",
            "--remotes=origin",
            "--format=%ae%n%ce",
        ],
    )?;
    Ok(out
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.rsplit_once('@')
                .map_or_else(|| "(none)".to_owned(), |(_, domain)| domain.to_lowercase())
        })
        .collect())
}

/// Compile a pattern; a pattern that does not compile is a bug in this crate, reported as an I/O error so the check
/// says `unknown` instead of panicking.
pub fn pattern(source: &str) -> io::Result<Regex> {
    Regex::new(source).map_err(io::Error::other)
}

/// `owner/repo` from the clone's origin url, or `None` when there is no GitHub origin.
pub fn slug_of(repo: &Path) -> io::Result<Option<String>> {
    let url = git(repo, &["remote", "get-url", "origin"])?;
    let slug = pattern(r"github\.com[:/]([^/]+/[^/]+?)(?:\.git)?/?$")?;
    Ok(slug
        .captures(url.trim())
        .and_then(|caps| caps.get(1))
        .map(|found| found.as_str().to_owned()))
}
