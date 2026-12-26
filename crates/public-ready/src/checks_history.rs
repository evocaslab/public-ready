//! `client-names`: no client's name and no tailnet host anywhere in what the history would publish.
//!
//! [`crate::scan`] reads every file version, commit message, identity, file name, ref name and tag of local branches,
//! tags and `origin`, then the same in a mirror clone of `origin`: a host such as GitHub keeps pull request refs that
//! the owner cannot delete, so a clean set of branches is not enough. The names come only from the `--client-names`
//! file. A finding names the commit and the file, never the matched value.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use regex::Regex;

use crate::git::{base_name, pattern, slug_of};
use crate::scan::{self, judged};
use crate::{Options, Outcome};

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

/// No client name and no tailnet host in the history, the tags or `origin`'s other refs.
///
/// Without a name to look for only hosts are looked for, so a clean result is `unknown`; the same holds for a name
/// too short to look for, a shallow clone and an `origin` that is not read.
pub fn client_names(repo: &Path, options: &Options) -> io::Result<Outcome> {
    let own = slug_of(repo)?.map_or_else(
        || base_name(repo),
        |slug| slug.rsplit('/').next().unwrap_or_default().to_owned(),
    );
    let listed = options.client_names.as_deref().unwrap_or_default();
    let needles = Needles::new(listed, &own)?;
    let history = scan::published(repo, options, !listed.is_empty(), &|_, line| {
        needles.found(line).into_iter().collect()
    })?;
    let mut gaps = Vec::new();
    if options.client_names.is_none() {
        gaps.push("no --client-names list: only tailnet hosts were looked for".to_owned());
    } else if listed.is_empty() {
        gaps.push(
            "the --client-names list is empty: only tailnet hosts were looked for".to_owned(),
        );
    }
    let short = listed.iter().filter(|name| name.len() < MIN_NAME).count();
    if short > 0 {
        gaps.push(format!(
            "{short} name(s) shorter than {MIN_NAME} characters not looked for"
        ));
    }
    Ok(judged(
        &[],
        Some(history),
        gaps,
        scan::Opaque::new(),
        &options.accepted,
        || "history, tags and every ref of origin clean".to_owned(),
    ))
}
