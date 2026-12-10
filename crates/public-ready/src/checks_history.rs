//! `client-names`: no client's name and no tailnet host anywhere in what the history would publish.
//!
//! It reads every patch, commit message, file name, tag name and tag message of local branches, tags and `origin`,
//! then the same in a mirror clone of `origin`: a host such as GitHub keeps pull request refs that the owner cannot
//! delete, so a clean set of branches is not enough. The names come only from the `--client-names` file. A finding
//! names the commit and the file, never the matched value.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use regex::Regex;

use crate::checks::shown;
use crate::checks_remote::{LiveRemote, Remote};
use crate::git::{base_name, git, pattern, slug_of};
use crate::{Options, Outcome};

/// The refs of a clone that go public (the same as `emails`).
const LOCAL_REFS: [&str; 3] = ["--branches", "--tags", "--remotes=origin"];

/// Shorter names would match ordinary words.
const MIN_NAME: usize = 3;

struct Needles {
    names: Option<Regex>,
    host: Regex,
}

impl Needles {
    fn new(names: &[String], own: &str) -> io::Result<Self> {
        let own = joined(own);
        let wanted: BTreeSet<String> = names
            .iter()
            .filter(|name| name.len() >= MIN_NAME && joined(name) != own)
            .map(|name| {
                // `demo app`, `demo-app`, `demo_app` and `demoapp` are one name.
                let parts: Vec<String> = words(name).map(regex::escape).collect();
                parts.join("[-_ ]?")
            })
            .filter(|part| !part.is_empty())
            .collect();
        let names = if wanted.is_empty() {
            None
        } else {
            let any: Vec<String> = wanted.into_iter().collect();
            Some(pattern(&format!(
                "(?i)(?:^|[^a-z0-9])(?:{})(?:$|[^a-z0-9])",
                any.join("|")
            ))?)
        };
        Ok(Self {
            names,
            // `\x2e` is a dot: this line must not match its own pattern.
            host: pattern(r"(?i)\b(?:[a-z0-9][a-z0-9-]*\x2e)+ts\x2enet\b")?,
        })
    }

    /// What the line holds, in the words of the finding; `None` when it is clean.
    fn found(&self, line: &str) -> Option<&'static str> {
        if self
            .names
            .as_ref()
            .is_some_and(|names| names.is_match(line))
        {
            return Some("client name");
        }
        self.host
            .find_iter(line)
            .any(|host| !host.as_str().to_lowercase().contains("example"))
            .then_some("tailnet host")
    }
}

fn words(name: &str) -> impl Iterator<Item = &str> {
    name.split(|c: char| c == '-' || c == '_' || c.is_whitespace())
        .filter(|word| !word.is_empty())
}

fn joined(name: &str) -> String {
    words(name).collect::<String>().to_lowercase()
}

/// Findings in the history of `repo` over `refs`, one per commit and file (or tag).
fn scan(repo: &Path, refs: &[&str], needles: &Needles) -> io::Result<BTreeSet<String>> {
    let mut hits = BTreeSet::new();
    let mut args = vec![
        "log",
        "-p",
        "-U0",
        "--no-color",
        "--no-textconv",
        "--no-ext-diff",
        "--diff-merges=first-parent",
        "--format=%x01%h%n%B",
    ];
    args.extend_from_slice(refs);
    let log = git(repo, &args)?;
    let mut commit = "";
    let mut place = "message".to_owned();
    for line in log.lines() {
        if let Some(sha) = line.strip_prefix('\u{1}') {
            commit = sha;
            "message".clone_into(&mut place);
            continue;
        }
        if let Some(paths) = line.strip_prefix("diff --git ") {
            let path = paths.rsplit_once(" b/").map_or(paths, |(_, path)| path);
            // A file name that holds the value is not repeated.
            if let Some(what) = needles.found(path) {
                "a file".clone_into(&mut place);
                hits.insert(format!("{commit} file name ({what})"));
            } else {
                path.clone_into(&mut place);
            }
            continue;
        }
        if let Some(what) = needles.found(line) {
            hits.insert(format!("{commit} {place} ({what})"));
        }
    }
    let tags = git(
        repo,
        &[
            "for-each-ref",
            "--format=%01%(objectname:short)%0a%(refname:short)%0a%(contents)",
            "refs/tags",
        ],
    )?;
    let mut tag = "";
    for line in tags.lines() {
        if let Some(sha) = line.strip_prefix('\u{1}') {
            tag = sha;
            continue;
        }
        if let Some(what) = needles.found(line) {
            hits.insert(format!("tag at {tag} ({what})"));
        }
    }
    Ok(hits)
}

/// Findings in a throwaway mirror clone of `url`, or `None` when it cannot be cloned.
fn scan_mirror(
    url: &str,
    needles: &Needles,
    remote: &dyn Remote,
) -> io::Result<Option<BTreeSet<String>>> {
    let folder = tempfile::tempdir()?;
    let into = folder.path().join("mirror.git");
    if !remote.mirror(url, &into) {
        return Ok(None);
    }
    scan(&into, &["--all"], needles).map(Some)
}

/// No client name and no tailnet host in the history, the tags or `origin`'s other refs.
///
/// Without a `--client-names` file only hosts are looked for, so a clean result is `unknown`; the same holds when
/// `origin` cannot be read (or `--offline`).
pub fn client_names(repo: &Path, options: &Options) -> io::Result<Outcome> {
    let own = slug_of(repo)?.map_or_else(
        || base_name(repo),
        |slug| slug.rsplit('/').next().unwrap_or_default().to_owned(),
    );
    let needles = Needles::new(options.client_names.as_deref().unwrap_or_default(), &own)?;
    let hits: Vec<String> = scan(repo, &LOCAL_REFS, &needles)?.into_iter().collect();
    if !hits.is_empty() {
        return Ok(Outcome::fail(shown(&hits)));
    }
    if options.client_names.is_none() {
        return Ok(Outcome::unknown(
            "no --client-names list: only tailnet hosts were looked for, none found",
        ));
    }
    let url = git(repo, &["remote", "get-url", "origin"])?;
    let url = url.trim();
    if url.is_empty() {
        return Ok(Outcome::ok("history and tags clean (no origin)"));
    }
    if options.offline {
        return Ok(Outcome::unknown(
            "history and tags clean; origin's other refs not read (--offline)",
        ));
    }
    let live = LiveRemote;
    let remote: &dyn Remote = options.remote.as_deref().unwrap_or(&live);
    Ok(match scan_mirror(url, &needles, remote)? {
        None => Outcome::unknown("history and tags clean; origin could not be mirrored"),
        Some(found) if found.is_empty() => {
            Outcome::ok("history, tags and every ref of origin clean")
        }
        Some(found) => {
            let found: Vec<String> = found.into_iter().collect();
            Outcome::fail(format!("on origin only (a pull ref?): {}", shown(&found)))
        }
    })
}
