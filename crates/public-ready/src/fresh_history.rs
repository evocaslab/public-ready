//! `public-ready fresh-history`: copy a repo's tracked files into a new repo with one commit, so a repo can go
//! public without its history. Port of an earlier Python script.
//!
//! `plan` is a dry run; `apply` copies, commits and compares the two commits byte for byte.The old repo is never touched or
//! deleted; the steps after the copy (check, create, archive) are printed for the maintainer to run.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::git::{base_name, git, git_output};

/// Tracked paths that look private: an exact path or a folder prefix.
const PRIVATE_MARKERS: [&str; 3] = [
    concat!("registry", "/private"),
    ".env",
    ".claude/settings.local.json",
];

/// The clone folder for a path, `owner/repo` or a bare `repo` (looked up as `<root>/repos/*/<repo>`).
#[must_use]
pub fn resolve(repo: &str, root: &Path) -> Option<PathBuf> {
    let direct = Path::new(repo);
    if direct.is_dir() {
        return fs::canonicalize(direct).ok();
    }
    let base = root.join("repos");
    if repo.contains('/') {
        let candidate = base.join(repo);
        return candidate.is_dir().then_some(candidate);
    }
    let mut owners: Vec<PathBuf> = fs::read_dir(&base)
        .ok()?
        .filter_map(Result::ok)
        .map(|item| item.path())
        .collect();
    owners.sort();
    owners
        .into_iter()
        .map(|owner| owner.join(repo))
        .find(|candidate| candidate.is_dir())
}

/// Every tracked path of the current tree, as `git ls-files -z` lists it.
fn listed(repo: &Path) -> io::Result<Vec<String>> {
    Ok(git(repo, &["ls-files", "-z"])?
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Tracked regular files (links and submodules are left behind).
pub fn tracked(repo: &Path) -> io::Result<Vec<String>> {
    Ok(listed(repo)?
        .into_iter()
        .filter(|name| fs::symlink_metadata(repo.join(name)).is_ok_and(|meta| meta.is_file()))
        .collect())
}

/// What a copy does not carry among the tracked entries: links and submodules.
pub fn left_behind(repo: &Path) -> io::Result<Vec<String>> {
    let copied = tracked(repo)?;
    Ok(listed(repo)?
        .into_iter()
        .filter(|name| !copied.contains(name))
        .map(|name| format!("{name} (link or submodule)"))
        .collect())
}

/// Tracked paths that look private and need a look before the copy is published.
#[must_use]
pub fn private_hits(files: &[String]) -> Vec<&String> {
    files
        .iter()
        .filter(|file| {
            PRIVATE_MARKERS
                .iter()
                .any(|marker| *file == marker || file.starts_with(&format!("{marker}/")))
        })
        .collect()
}

/// `owner/repo` of a clone folder, from its last two path parts.
fn slug(repo: &Path) -> String {
    let owner = repo.parent().map_or_else(String::new, base_name);
    format!("{owner}/{}", base_name(repo))
}

/// The maintainer's own steps after a verified copy.
#[must_use]
pub fn commands(repo: &Path, target: &str) -> Vec<String> {
    let slug = slug(repo);
    vec![
        format!("cd {target} && just repos-public-ready {target}"),
        format!(
            "gh repo create {slug}-public --private --source {target} --push   # rename as the brand says"
        ),
        format!(
            "gh repo archive {slug} --yes   # only after the new repo is checked; the old repo is never deleted"
        ),
    ]
}

/// The plan lines: counts, risks, what stays behind.
pub fn report(repo: &Path, target: Option<&str>) -> io::Result<Vec<String>> {
    let files = tracked(repo)?;
    let counted = git(repo, &["rev-list", "--count", "HEAD"])?;
    let commits = match counted.trim() {
        "" => "0",
        number => number,
    };
    let mut lines = vec![
        format!(
            "plan   source {}: {} tracked files copied in one commit",
            slug(repo),
            files.len()
        ),
        format!("plan   left behind: {commits} commits of history, untracked and ignored files"),
    ];
    lines.extend(
        left_behind(repo)?
            .into_iter()
            .map(|item| format!("plan   left behind: {item}")),
    );
    lines.extend(private_hits(&files).into_iter().map(|hit| {
        format!(
            "warn   tracked and private-looking: {hit} (remove it before the copy is published)"
        )
    }));
    lines.push(
        "plan   rotate any leaked secret first: a fresh history does not un-leak it".to_owned(),
    );
    lines.extend(
        commands(repo, target.unwrap_or("<TARGET>"))
            .into_iter()
            .map(|command| format!("next   {command}")),
    );
    Ok(lines)
}

/// `fresh-history plan`: print the dry run; changes nothing. Returns the exit code.
pub fn plan(repo: &str, root: &Path, out: &mut dyn Write, err: &mut dyn Write) -> io::Result<u8> {
    let Some(folder) = resolve(repo, root) else {
        writeln!(err, "unknown repo {repo}")?;
        return Ok(1);
    };
    for line in report(&folder, None)? {
        writeln!(out, "{line}")?;
    }
    Ok(0)
}

/// The git steps after `init` that make the new repo, as (name printed on failure, arguments).
const STEPS: [(&str, &[&str]); 2] = [
    // `-f`: a tracked file can match an ignore rule, the repo's own or the machine's.
    ("add", &["add", "-A", "-f"]),
    (
        "-c",
        &[
            "-c",
            "user.name=fresh-history",
            "-c",
            "user.email=noreply@invalid",
            "commit",
            "-q",
            "-m",
            "Initial commit",
        ],
    ),
];

/// The object id of every path of `HEAD`.
fn committed(repo: &Path) -> io::Result<BTreeMap<String, String>> {
    Ok(git(repo, &["ls-tree", "-r", "-z", "HEAD"])?
        .split('\0')
        .filter_map(|entry| entry.split_once('\t'))
        .map(|(meta, name)| {
            let id = meta.rsplit(' ').next().unwrap_or_default();
            (name.to_owned(), id.to_owned())
        })
        .collect())
}

/// Files of `names` whose content in the commit of `target` is missing or not the one in the commit of `source`.
fn mismatches(source: &Path, target: &Path, names: &[String]) -> io::Result<Vec<String>> {
    let wanted = committed(source)?;
    let copied = committed(target)?;
    Ok(names
        .iter()
        .filter(|&name| !copied.contains_key(name) || copied.get(name) != wanted.get(name))
        .cloned()
        .collect())
}

/// `fresh-history apply`: copy the tracked files into a new local repo (one commit), verify, print the next
/// commands. Returns the exit code.
pub fn apply(
    repo: &str,
    target: &Path,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    let Some(folder) = resolve(repo, root) else {
        writeln!(err, "unknown repo {repo}")?;
        return Ok(1);
    };
    if target.exists() {
        writeln!(err, "refused: {} exists", target.display())?;
        return Ok(1);
    }
    if !git(&folder, &["status", "--porcelain", "-uno"])?
        .trim()
        .is_empty()
    {
        writeln!(
            err,
            "refused: the source has uncommitted changes; the copy would not match the commit"
        )?;
        return Ok(1);
    }
    let files = tracked(&folder)?;
    for name in &files {
        let dest = target.join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(folder.join(name), dest)?;
    }
    fs::create_dir_all(target)?;
    // The same object format, so that the ids of the two commits can be compared.
    let format = git(&folder, &["rev-parse", "--show-object-format"])?;
    let format = format!("--object-format={}", format.trim());
    let init: &[&str] = &["init", "-q", "-b", "main", &format];
    for (label, args) in std::iter::once(("init", init)).chain(STEPS) {
        let done = git_output(target, args)?;
        if !done.status.success() {
            writeln!(
                err,
                "git {label} failed in {}: {}",
                target.display(),
                String::from_utf8_lossy(&done.stderr).trim()
            )?;
            return Ok(1);
        }
    }
    let missing = mismatches(&folder, target, &files)?;
    if let Some(first) = missing.first() {
        writeln!(
            err,
            "FAIL   {} files differ or are missing, first: {first}",
            missing.len()
        )?;
        return Ok(1);
    }
    writeln!(
        out,
        "ok     {} files copied and verified byte for byte into {}",
        files.len(),
        target.display()
    )?;
    for command in commands(&folder, &target.display().to_string()) {
        writeln!(out, "next   {command}")?;
    }
    Ok(0)
}
