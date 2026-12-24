//! The ported checks: `private-paths`, `emails`, `license-readme` and `self-hosted`.
//!
//! Each takes the clone's folder, reads it without writing, and returns an [`Outcome`]; an `Err` means the check
//! could not read its input and is reported as `unknown` by [`crate::run_checks`].

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use regex::Regex;

use crate::Outcome;
use crate::git::{
    TrackedFile, base_name, identity_domains, lines_matching, pattern, slug_of, tracked_text,
};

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

/// No private folder, absolute home path or private repo name in a tracked file.
///
/// `private_names` (lower-case `owner/repo`, from the `--private-names` file) is the only source of names; with
/// none, only the folder and home-path parts run.
pub fn private_paths(repo: &Path, private_names: &[String]) -> io::Result<Outcome> {
    let files = tracked_text(repo)?;
    // `[/]` keeps this source line from matching its own pattern.
    let folder = pattern(r"registry[/]private")?;
    let home = pattern(r"(?:/home/[a-z][\w.-]*/|/Users/[A-Za-z][\w.-]*/|[A-Z]:\\Users\\)")?;
    let mut hits: Vec<String> = lines_matching(&files, &folder)
        .into_iter()
        .map(|hit| format!("{hit} (private folder)"))
        .collect();
    hits.extend(
        lines_matching(&files, &home)
            .into_iter()
            .map(|hit| format!("{hit} (home path)")),
    );
    let names: BTreeSet<String> = private_names
        .iter()
        .map(|name| name.to_lowercase())
        .collect();
    for name in &names {
        let literal = pattern(&format!("(?i){}", regex::escape(name)))?;
        hits.extend(
            lines_matching(&files, &literal)
                .into_iter()
                .map(|hit| format!("{hit} (private repo name)")),
        );
    }
    if hits.is_empty() {
        Ok(Outcome::ok(format!("{} tracked files clean", files.len())))
    } else {
        Ok(Outcome::fail(shown(&hits)))
    }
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
    email.captures_iter(line).any(|caps| {
        let (Some(whole), Some(domain)) = (caps.get(0), caps.get(1)) else {
            return false;
        };
        let before = line
            .get(..whole.start())
            .and_then(|head| head.chars().next_back());
        let after = line.get(whole.end()..).and_then(|tail| tail.chars().next());
        let blocked_before = before.is_some_and(|c| is_word(c) || "\\.+-".contains(c));
        let blocked_after = after.is_some_and(|c| is_word(c) || c == '.' || c == '-');
        !blocked_before && !blocked_after && unsafe_domain(&domain.as_str().to_lowercase())
    })
}

/// Whether a path is a lock file (`Cargo.lock`, `package-lock.json`, `uv.lock`).
fn is_lock_file(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.contains("lock") && base.chars().all(|c| is_word(c) || c == '.' || c == '-')
}

/// No personal e-mail address in a tracked file or in the commit authors and committers.
pub fn emails(repo: &Path) -> io::Result<Outcome> {
    let email = pattern(r"[\w.+-]+@([A-Za-z][A-Za-z0-9-]*(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,})")?;
    let files = tracked_text(repo)?;
    let mut hits: Vec<String> = Vec::new();
    for file in files.iter().filter(|file| !is_lock_file(&file.name)) {
        for (index, line) in file.text.lines().enumerate() {
            if has_unsafe_email(line, &email) {
                hits.push(format!("{}:{}", file.name, index + 1));
            }
        }
    }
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
    if !hits.is_empty() {
        problems.push(shown(&hits));
    }
    if problems.is_empty() {
        Ok(Outcome::ok(
            "tracked files and commit identities use safe domains only",
        ))
    } else {
        Ok(Outcome::fail(problems.join("; ")))
    }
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

/// No workflow targets a self-hosted runner.
///
/// Also the `vars.RUNNER` indirection private repos use (`runs-on: ${{ vars.RUNNER || 'ubuntu-latest' }}`): an org
/// or repo variable set to a self-hosted label would send a public repo's pull requests to our machine.
pub fn self_hosted(repo: &Path) -> io::Result<Outcome> {
    let workflow = pattern(r"^\.github/workflows/.*\.ya?ml$")?;
    // The second branch is a YAML list item only: a flag such as `--deny-self-hosted-runners` is not a runner.
    let runner = pattern(r#"(?i)runs-on:.*(self-hosted|vars\.RUNNER)|^\s*-\s+["']?self-hosted\b"#)?;
    let flows: Vec<TrackedFile> = tracked_text(repo)?
        .into_iter()
        .filter(|file| workflow.is_match(&file.name))
        .collect();
    let hits = lines_matching(&flows, &runner);
    if hits.is_empty() {
        Ok(Outcome::ok(format!(
            "{} workflow(s), none self-hosted",
            flows.len()
        )))
    } else {
        Ok(Outcome::fail(shown(&hits)))
    }
}
