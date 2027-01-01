//! The ported checks: `private-paths`, `emails`, `license-readme` and `self-hosted`.
//!
//! Each takes the clone's folder, reads it without writing, and returns an [`Outcome`]; an `Err` means the check
//! could not read its input and is reported as `unknown` by [`crate::run_checks`].

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use regex::Regex;

use crate::git::{base_name, identity_domains, pattern, slug_of};
use crate::repo_names::RepoNames;
use crate::scan::{self, Spot, judged, opaque_of, tracked_read};
use crate::{Options, Outcome};

/// How many `path:line` hits a detail names before it says `(+N more)`.
const MAX_SHOWN: usize = 5;

/// Reserved names (RFC 2606, RFC 6761; `.internal` by ICANN for private use) can never be a person's mailbox, so an
/// address under them is test data, not a leak. A subdomain of a safe entry is safe too.
pub const SAFE_EMAIL_DOMAINS: [&str; 14] = [
    "test",
    "invalid",
    "example",
    "localhost",
    "internal",
    "hq.local",
    "users.noreply.github.com",
    "evocaslab.com",
    "noreply.github.com",
    "github.com",
    "anthropic.com",
    "example.com",
    "example.org",
    "example.net",
];

/// `LICENSE-MIT` and `LICENSE-APACHE` are the dual-licence layout.
const LICENSE_NAMES: [&str; 8] = [
    "LICENSE",
    "LICENSE.md",
    "LICENSE.txt",
    "LICENCE",
    "COPYING",
    "UNLICENSE",
    "LICENSE-MIT",
    "LICENSE-APACHE",
];

const README_NAMES: [&str; 4] = ["README.md", "README", "README.rst", "README.txt"];

/// The first few `path:line` hits and the count.
pub(crate) fn shown(hits: &[String]) -> String {
    let extra = if hits.len() > MAX_SHOWN {
        format!(" (+{} more)", hits.len() - MAX_SHOWN)
    } else {
        String::new()
    };
    let first: Vec<&str> = hits.iter().take(MAX_SHOWN).map(String::as_str).collect();
    format!("{}{extra}", first.join(", "))
}

/// The rules of `private-paths`.
struct PathRules {
    folder: Regex,
    home: Regex,
    names: Option<RepoNames>,
}

impl PathRules {
    fn new(private_names: &[String]) -> io::Result<Self> {
        Ok(Self {
            // `[/]` keeps this source line from matching its own pattern.
            folder: pattern(r"registry[/]private")?,
            home: pattern(
                r"(?:/home/[a-z][\w.-]*/|/Users/[A-Za-z][\w.-]*/|[A-Z]:\\Users\\[A-Za-z])",
            )?,
            names: RepoNames::new(private_names)?,
        })
    }

    fn found(&self, line: &str) -> Vec<&'static str> {
        let mut found = Vec::new();
        if self.folder.is_match(line) {
            found.push("private folder");
        }
        if self.home.is_match(line) {
            found.push("home path");
        }
        if self
            .names
            .as_ref()
            .is_some_and(|names| names.found_in(line))
        {
            found.push("private repo name");
        }
        found
    }
}

/// `path:line (rule)` in the tracked files, a path that itself holds a finding left out.
fn tree_hits(
    files: &[crate::git::TrackedFile],
    found: &dyn Fn(&str, &str) -> Vec<&'static str>,
) -> Vec<String> {
    let mut hits = Vec::new();
    for file in files {
        let named = found(&file.name, &file.name);
        let shown = if named.is_empty() {
            file.name.as_str()
        } else {
            "a tracked file"
        };
        hits.extend(
            named
                .iter()
                .map(|what| format!("{shown}: file name ({what})")),
        );
        for (index, line) in file.text.lines().enumerate() {
            hits.extend(
                found(&file.name, line)
                    .into_iter()
                    .map(|what| format!("{shown}:{} ({what})", index + 1)),
            );
        }
    }
    hits
}

/// The gap of tracked files that could not be read.
fn unread_gap(unread: &[String]) -> Option<String> {
    (!unread.is_empty()).then(|| {
        format!(
            "{} tracked file(s) not read (over 10 MB, missing or unreadable): {}",
            unread.len(),
            shown(unread)
        )
    })
}

/// What an `ok` covers.
fn scope(quick: bool) -> &'static str {
    if quick {
        " (history not read: --quick)"
    } else {
        ", history and origin clean"
    }
}

/// No private folder, absolute home path or private repo name in a tracked file or anywhere in the history.
///
/// `options.private_names` (from the `--private-names` file) is the only source of names; with none, only the folder
/// and home-path parts run and a clean result is `unknown`. The checked repo's own name is left out: publishing the
/// repo makes it public anyway.
pub fn private_paths(repo: &Path, options: &Options) -> io::Result<Outcome> {
    let rules = PathRules::new(&without_own(repo, &options.private_names))?;
    let (files, unread) = tracked_read(repo)?;
    let tree = tree_hits(&files, &|_, line| rules.found(line));
    let history = if options.quick {
        None
    } else {
        Some(scan::published(repo, options, true, &|_, line| {
            rules.found(line)
        })?)
    };
    let mut gaps: Vec<String> = unread_gap(&unread).into_iter().collect();
    if options.private_names.iter().all(String::is_empty) {
        gaps.push(
            "no private names (--private-names is missing or empty): they were not looked for"
                .to_owned(),
        );
    }
    let opaque = opaque_of(repo, &files)?;
    Ok(judged(
        &tree,
        history,
        gaps,
        opaque,
        &options.accepted,
        || {
            format!(
                "{} tracked files clean{}",
                files.len(),
                scope(options.quick)
            )
        },
    ))
}

/// `names` without the repo's own `owner/repo` and bare name (from `origin`, else the folder).
fn without_own(repo: &Path, names: &[String]) -> Vec<String> {
    let slug = slug_of(repo).ok().flatten().map(|slug| slug.to_lowercase());
    let bare = slug.as_deref().map_or_else(
        || base_name(repo).to_lowercase(),
        |slug| slug.rsplit('/').next().unwrap_or_default().to_owned(),
    );
    names
        .iter()
        .filter(|name| {
            let name = name.to_lowercase();
            name != bare && Some(&name) != slug.as_ref()
        })
        .cloned()
        .collect()
}

/// Whether `domain` is outside the safe e-mail domains.
fn unsafe_domain(domain: &str) -> bool {
    !SAFE_EMAIL_DOMAINS
        .iter()
        .any(|safe| domain == *safe || domain.ends_with(&format!(".{safe}")))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `line` holds an address whose domain is unsafe.
///
/// The domain ends in letters (not `pkg@1.2.3` or `pkg@1.2.beta1`: lock files hold such `name@version` strings).
/// The local part may not follow a backslash (an escaped newline before a decorator such as `@app.route` is no address)
/// and the domain may not continue with `.`, `-` or a word character. The `regex` crate has no look-around, so
/// those two boundaries are tested on the characters around the match.
fn has_unsafe_email(line: &str, email: &Regex) -> bool {
    has_unsafe_email_labelled(line, email, 1)
}

/// Whether a path is a compressed picture, font or module, whose random bytes now and then look like an address.
fn is_compressed(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "avif"
                    | "ico"
                    | "pdf"
                    | "wasm"
                    | "woff"
                    | "woff2"
            )
        })
}

/// [`has_unsafe_email`] for a domain whose first label has at least `shortest` characters.
fn has_unsafe_email_labelled(line: &str, email: &Regex, shortest: usize) -> bool {
    email.captures_iter(line).any(|caps| {
        let (Some(whole), Some(domain)) = (caps.get(0), caps.get(1)) else {
            return false;
        };
        let before = line
            .get(..whole.start())
            .and_then(|head| head.chars().next_back());
        let after = line.get(whole.end()..).and_then(|tail| tail.chars().next());
        // In `\nalice@...` the match took the escape letter; only `\n@name` is a decorator and no address.
        let escaped = before == Some('\\')
            && matches!(whole.as_str().as_bytes(), [b'n' | b'r' | b't', next, ..] if *next != b'@');
        let blocked_before = !escaped && before.is_some_and(|c| is_word(c) || "\\.+-".contains(c));
        // A dot continues the domain only before a word character: a sentence may end in an address.
        let dotted = after == Some('.')
            && line
                .get(whole.end() + 1..)
                .and_then(|tail| tail.chars().next())
                .is_some_and(is_word);
        let blocked_after = dotted || after.is_some_and(|c| is_word(c) || c == '-');
        let long_enough = domain
            .as_str()
            .split('.')
            .next()
            .is_some_and(|label| label.len() >= shortest);
        let domain = domain.as_str().to_lowercase();
        !blocked_before
            && !blocked_after
            && long_enough
            && !is_file_name(&domain)
            && unsafe_domain(&domain)
    })
}

/// Whether what follows the `@` is the end of a file name such as `logo@dark.png` or `getty@tty1.service`: one label
/// and the extension of a picture or a systemd unit. `corp.io.png` still holds a domain.
fn is_file_name(domain: &str) -> bool {
    domain.rsplit_once('.').is_some_and(|(rest, extension)| {
        !rest.contains('.')
            && matches!(
                extension,
                "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "avif"
                    | "svg"
                    | "ico"
                    | "service"
                    | "socket"
                    | "timer"
            )
    })
}

/// Whether a path is a lock file (`Cargo.lock`, `uv.lock`, `package-lock.json`).
pub(crate) fn is_lock_file(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    Path::new(base)
        .extension()
        .is_some_and(|extension| extension == "lock")
        || matches!(
            base,
            "package-lock.json" | "npm-shrinkwrap.json" | "pnpm-lock.yaml" | "bun.lockb"
        )
}

fn email_pattern() -> io::Result<Regex> {
    pattern(r"[\w.+-]+@([A-Za-z][A-Za-z0-9-]*(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")
}

/// Whether `name <address>` holds one outside the safe domains, or none with a domain.
fn unsafe_identity(identity: &str, email: &Regex) -> bool {
    let (name, address) = identity.rsplit_once('<').unwrap_or((identity, ""));
    let address = address.trim_end_matches('>');
    let domain = address
        .rsplit_once('@')
        .map_or_else(|| "(none)".to_owned(), |(_, domain)| domain.to_lowercase());
    unsafe_domain(&domain) || has_unsafe_email(name, email)
}

/// No personal address in a tracked file or anywhere in the history: patches, messages, tags, names of files
/// and refs, authors, committers and taggers.
pub fn emails(repo: &Path, options: &Options) -> io::Result<Outcome> {
    let email = email_pattern()?;
    let found = |path: &str, line: &str| -> Vec<&'static str> {
        let shortest = if is_compressed(path) { 2 } else { 1 };
        if !is_lock_file(path) && has_unsafe_email_labelled(line, &email, shortest) {
            vec!["personal address"]
        } else {
            Vec::new()
        }
    };
    let (files, unread) = tracked_read(repo)?;
    let tree = tree_hits(&files, &found);
    let history = if options.quick {
        None
    } else {
        Some(scan::published(
            repo,
            options,
            true,
            &|spot, line| match spot {
                Spot::Identity if unsafe_identity(line, &email) => vec!["personal address"],
                Spot::Identity => Vec::new(),
                Spot::Content(path) => found(path, line),
                Spot::Message | Spot::TagMessage | Spot::RefName | Spot::FileName => {
                    found("", line)
                }
            },
        )?)
    };
    let bad = identity_domains(repo)?
        .into_iter()
        .filter(|domain| unsafe_domain(domain))
        .count();
    let mut problems: Vec<String> = Vec::new();
    if bad > 0 {
        problems.push(format!(
            "{bad} commit identity domain(s) outside the safe list (branches, tags, origin: see `%ae` in git log)"
        ));
    }
    problems.extend(tree);
    let gaps = unread_gap(&unread).into_iter().collect();
    let opaque = opaque_of(repo, &files)?;
    Ok(judged(
        &problems,
        history,
        gaps,
        opaque,
        &options.accepted,
        || {
            format!(
                "tracked files and commit identities use safe domains only{}",
                scope(options.quick)
            )
        },
    ))
}

/// `detail` without any private name, client name or personal address, so no finding repeats one.
pub(crate) fn redacted(detail: &str, options: &Options) -> String {
    let mut names: Vec<(usize, String)> = options
        .private_names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| (name.len(), regex::escape(name)))
        .collect();
    names.extend(
        options
            .client_names
            .iter()
            .flatten()
            .filter(|name| name.len() >= 4)
            .map(|name| (name.len(), format!(r"\b{}\b", regex::escape(name)))),
    );
    // The first alternative that matches wins: a shorter name first would leave the tail of a longer one.
    names.sort_by_key(|(length, _)| std::cmp::Reverse(*length));
    let wanted: Vec<String> = names.into_iter().map(|(_, name)| name).collect();
    let mut text = detail.to_owned();
    if !wanted.is_empty()
        && let Ok(names) = pattern(&format!("(?i){}", wanted.join("|")))
    {
        text = names.replace_all(&text, "[redacted]").into_owned();
    }
    if let Ok(email) = email_pattern()
        && has_unsafe_email(&text, &email)
    {
        text = email.replace_all(&text, "[redacted address]").into_owned();
    }
    text
}

/// Lower-case a name and drop `-`, `_` and white space, so `Demo App`, `demo-app` and `demo_app` compare equal.
fn squash(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !(c.is_whitespace() || *c == '-' || *c == '_'))
        .collect()
}

/// Require a LICENSE file and a README that names the project, `-` and `_` and case ignored.
///
/// The project name is the repo part of the origin url, so a worktree folder (`.worktrees/public-ready`) is measured
/// by the repo's name; the folder name is the fallback when there is no GitHub origin.
pub fn license_readme(repo: &Path) -> io::Result<Outcome> {
    let project = match slug_of(repo)? {
        Some(slug) => slug.rsplit('/').next().unwrap_or(&slug).to_owned(),
        None => base_name(repo),
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    for entry in fs::read_dir(repo)? {
        names.insert(entry?.file_name().to_string_lossy().into_owned());
    }
    let license = LICENSE_NAMES.iter().find(|name| names.contains(**name));
    let readme = README_NAMES.iter().find(|name| names.contains(**name));
    let mut problems: Vec<String> = Vec::new();
    if license.is_none() {
        problems.push("no LICENSE file".to_owned());
    }
    match readme {
        None => problems.push("no README".to_owned()),
        Some(name) => {
            let text = squash(&fs::read_to_string(repo.join(name))?);
            if !text.contains(&squash(&project)) {
                problems.push(format!("{name} does not name the project ({project})"));
            }
        }
    }
    match (license, readme) {
        (Some(license), Some(readme)) if problems.is_empty() => {
            Ok(Outcome::ok(format!("{license} and {readme}")))
        }
        _ => Ok(Outcome::fail(problems.join("; "))),
    }
}
