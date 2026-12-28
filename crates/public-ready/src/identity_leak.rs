//! `public-ready identity-leak`: find commits whose author or committer name or e-mail leaks a machine (a host
//! name, a host-like domain, a serial-like token), and clones whose own git config sets `user.*`. Read-only: it never edits a config or a history.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::git::{base_name, git, git_output, pattern};

/// E-mail domains that identify nobody.
const SAFE_DOMAINS: [&str; 6] = [
    "agent.invalid",
    "hq.local",
    "users.noreply.github.com",
    "github.com",
    "anthropic.com",
    "evocaslab.com",
];

/// Domain endings that name a machine or a home network, not a mail provider.
const HOSTLIKE_SUFFIXES: [&str; 6] = [
    ".local",
    ".lan",
    ".internal",
    ".localdomain",
    ".home",
    ".fritz.box",
];

/// A known name this long or longer is matched as a substring; a shorter one only as a whole word.
const MIN_SUBSTRING: usize = 4;

/// Separates the four fields of one `git log` line.
const SEP: char = '\u{1f}';

/// A token of 8 or more letters and digits that mixes at least two of each (not a word, not a number).
fn serial_like(text: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| token.len() >= 8)
        .any(|token| {
            token.chars().filter(char::is_ascii_digit).count() >= 2
                && token.chars().filter(char::is_ascii_alphabetic).count() >= 2
        })
}

/// This machine's short host name, lower case; empty when it cannot be read.
#[must_use]
pub fn local_host() -> String {
    for path in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(text) = fs::read_to_string(path) {
            let name = text.trim().split('.').next().unwrap_or_default();
            if !name.is_empty() {
                return name.to_lowercase();
            }
        }
    }
    std::env::var("HOSTNAME")
        .ok()
        .and_then(|name| name.split('.').next().map(str::to_lowercase))
        .unwrap_or_default()
}

/// Items of a YAML flow list such as `[a, "b"]`.
fn flow_items(text: &str) -> Vec<String> {
    text.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|item| item.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

/// Every machine `id:` and `hostnames:` entry of a `machines.yaml` text (a small reader for that one file).
#[must_use]
pub fn machine_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_machines = false;
    let mut in_hostnames = false;
    for line in text.lines() {
        let body = line.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '-']) {
            in_machines = body == "machines:";
            in_hostnames = false;
            continue;
        }
        if !in_machines {
            continue;
        }
        let entry = body.strip_prefix("- ").unwrap_or(body);
        if in_hostnames && body.starts_with("- ") && !entry.contains(": ") {
            names.push(entry.trim().trim_matches(['"', '\'']).to_owned());
            continue;
        }
        in_hostnames = false;
        if let Some(value) = entry.strip_prefix("id:") {
            names.push(value.trim().trim_matches(['"', '\'']).to_owned());
        } else if let Some(value) = entry.strip_prefix("hostnames:") {
            if value.trim().is_empty() {
                in_hostnames = true;
            } else {
                names.extend(flow_items(value));
            }
        }
    }
    names
}

/// This machine's short host name (`host`), `extra`, and the registry's ids and `hostnames:`, lower case.
#[must_use]
pub fn known_names(registry: &Path, extra: &[String], host: &str) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = std::iter::once(host.to_owned())
        .chain(extra.iter().cloned())
        .map(|name| name.to_lowercase())
        .collect();
    if let Ok(text) = fs::read_to_string(registry) {
        names.extend(machine_names(&text).into_iter().map(|n| n.to_lowercase()));
    }
    names.retain(|name| !name.is_empty());
    names
}

/// Why one name and e-mail pair leaks a machine, as short phrases; empty when it is fine.
pub fn reasons(name: &str, email: &str, known: &BTreeSet<String>) -> io::Result<Vec<&'static str>> {
    let mut found = Vec::new();
    let lowered = format!("{name} {email}").to_lowercase();
    let word: Regex = pattern(r"[^a-z0-9-]+")?;
    let tokens: BTreeSet<&str> = word.split(&lowered).collect();
    if known.iter().any(|known_name| {
        if known_name.len() >= MIN_SUBSTRING {
            lowered.contains(known_name.as_str())
        } else {
            tokens.contains(known_name.as_str())
        }
    }) {
        found.push("known host name");
    }
    let domain = email
        .rsplit_once('@')
        .map_or(email, |(_, rest)| rest)
        .to_lowercase();
    if !domain.is_empty()
        && !SAFE_DOMAINS.contains(&domain.as_str())
        && !domain.ends_with(".invalid")
    {
        if !domain.contains('.') || HOSTLIKE_SUFFIXES.iter().any(|end| domain.ends_with(end)) {
            found.push("host-like e-mail domain");
        } else if serial_like(domain.split('.').next().unwrap_or_default()) {
            found.push("serial-like token in the e-mail domain");
        }
    }
    if serial_like(name) {
        found.push("serial-like token in the name");
    }
    Ok(found)
}

/// One (name, e-mail) pair and how many commits carry it, in the order first seen.
type Counted = Vec<((String, String), usize)>;

fn count(seen: &mut Counted, who: (String, String)) {
    if let Some(entry) = seen.iter_mut().find(|(found, _)| *found == who) {
        entry.1 += 1;
    } else {
        seen.push((who, 1));
    }
}

/// Every (name, e-mail) pair seen as author or committer over all refs, with its commit count.
pub fn identities(repo: &Path) -> io::Result<Counted> {
    let format = format!("--format=%an{SEP}%ae{SEP}%cn{SEP}%ce");
    let text = git(repo, &["log", "--exclude=refs/backup/*", "--all", &format])?;
    let mut seen = Counted::new();
    for line in text.lines() {
        let mut parts = line.split(SEP).map(str::to_owned);
        let mut next = || parts.next().unwrap_or_default();
        let (an, ae, cn, ce) = (next(), next(), next(), next());
        let committer_differs = (&cn, &ce) != (&an, &ae);
        count(&mut seen, (an, ae));
        if committer_differs {
            count(&mut seen, (cn, ce));
        }
    }
    Ok(seen)
}

/// Clone folders under `<root>/repos/<owner>/<repo>` (a worktree, whose `.git` is a file, is skipped), narrowed to
/// `wanted` (`repo` or `owner/repo`) when it is not empty.
#[must_use]
pub fn clones(root: &Path, wanted: &[String]) -> Vec<PathBuf> {
    let sorted_dirs = |folder: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|item| item.path())
            .collect();
        found.sort();
        found
    };
    let found: Vec<PathBuf> = sorted_dirs(&root.join("repos"))
        .iter()
        .flat_map(|owner| sorted_dirs(owner))
        .filter(|repo| repo.join(".git").is_dir())
        .collect();
    if wanted.is_empty() {
        return found;
    }
    found
        .into_iter()
        .filter(|repo| {
            let name = base_name(repo);
            let owner = repo.parent().map_or_else(String::new, base_name);
            wanted.contains(&name) || wanted.contains(&format!("{owner}/{name}"))
        })
        .collect()
}

/// `owner/repo` of a folder, from its last two path parts.
fn slug(path: &Path) -> String {
    format!(
        "{}/{}",
        path.parent().map_or_else(String::new, base_name),
        base_name(path)
    )
}

/// `identity-leak check`: `owner/repo: N` flagged commits per clone (0 is clean), findings indented below.
/// Returns the exit code (1 when any commit is flagged).
pub fn check(
    root: &Path,
    wanted: &[String],
    hosts: &[String],
    out: &mut dyn Write,
) -> io::Result<u8> {
    let known = known_names(
        &root.join("registry").join("shared").join("machines.yaml"),
        hosts,
        &local_host(),
    );
    let mut targets: Vec<(String, PathBuf)> = clones(root, wanted)
        .into_iter()
        .map(|path| (slug(&path), path))
        .collect();
    if wanted.is_empty() {
        targets.insert(0, ("hq".to_owned(), root.to_path_buf()));
    }
    let mut total = 0;
    for (name, path) in targets {
        let mut findings = Vec::new();
        for ((an, ae), n) in identities(&path)? {
            let why = reasons(&an, &ae, &known)?;
            if !why.is_empty() {
                findings.push((an, ae, n, why));
            }
        }
        let flagged: usize = findings.iter().map(|finding| finding.2).sum();
        total += flagged;
        writeln!(out, "{name}: {flagged}")?;
        for (an, ae, n, why) in findings {
            writeln!(out, "  {n} commit(s): {}: {an} <{ae}>", why.join("; "))?;
        }
    }
    Ok(u8::from(total > 0))
}

/// The `user.*` keys set in a clone's own `.git/config` (not the global one); empty when none.
pub fn local_user_keys(repo: &Path) -> io::Result<Vec<String>> {
    let done = git_output(
        repo,
        &[
            "config",
            "--local",
            "--name-only",
            "--get-regexp",
            r"^user\.",
        ],
    )?;
    if !done.status.success() {
        return Ok(Vec::new());
    }
    Ok(String::from_utf8_lossy(&done.stdout)
        .split_whitespace()
        .map(str::to_owned)
        .collect())
}

/// `identity-leak config`: clones whose local config still has a `[user]` section, with the command that removes
/// it (read-only: the command is the maintainer's to run). Returns the exit code (1 when any clone has one).
pub fn config(root: &Path, wanted: &[String], out: &mut dyn Write) -> io::Result<u8> {
    let mut targets = clones(root, wanted);
    if wanted.is_empty() {
        targets.insert(0, root.to_path_buf());
    }
    let mut dirty = 0;
    for path in targets {
        let keys = local_user_keys(&path)?;
        if !keys.is_empty() {
            dirty += 1;
            writeln!(out, "{}: local {}", slug(&path), keys.join(", "))?;
            writeln!(
                out,
                "  git -C {} config --local --remove-section user",
                path.display()
            )?;
        }
    }
    writeln!(out, "{dirty} clone(s) with a [user] section")?;
    Ok(u8::from(dirty > 0))
}
