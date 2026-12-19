//! `community-files`: the files a stranger meets in a public repo, and private vulnerability reporting.
//!
//! GitHub gives a repo the community files of its owner's public `.github` repo when it has none of its own, so the
//! check reads the clone first and the owner's defaults (through [`Remote`]) only for what the clone lacks. The issue
//! forms are one unit: a repo with any file in its own `.github/ISSUE_TEMPLATE/` gets none of the default ones.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::Outcome;
use crate::checks_remote::Remote;
use crate::git::{TrackedFile, pattern, slug_of, tracked_text};

/// Looked up in each of [`PLACES`], without regard to case.
const HEALTH_FILES: [&str; 4] = [
    "SECURITY.md",
    "CONTRIBUTING.md",
    "SUPPORT.md",
    "CODE_OF_CONDUCT.md",
];

/// The folders GitHub reads a community file from.
const PLACES: [&str; 3] = [".github/", "", "docs/"];

const FORMS_FOLDER: &str = ".github/issue_template/";

/// A bug form and a feature form.
const MIN_FORMS: usize = 2;

/// The owner's default community files, as far as they can be read.
struct Defaults {
    /// Paths of the public `.github` repo; empty when the owner has none or they were not read.
    names: Vec<String>,
    /// Why they were not read, when they were not.
    unread: Option<String>,
}

impl Defaults {
    fn found(names: Vec<String>) -> Self {
        Self {
            names,
            unread: None,
        }
    }

    fn unread(why: String) -> Self {
        Self {
            names: Vec::new(),
            unread: Some(why),
        }
    }
}

fn defaults(owner: Option<&str>, remote: Option<&dyn Remote>) -> Defaults {
    let Some(owner) = owner else {
        return Defaults::found(Vec::new());
    };
    let Some(remote) = remote else {
        return Defaults::unread("offline".to_owned());
    };
    let path = format!("repos/{owner}/.github");
    let (status, meta) = remote.gh_get(&path);
    if status == 404 {
        return Defaults::found(Vec::new());
    }
    let Some(private) = flag(status, meta.as_ref(), "private") else {
        return Defaults::unread(format!("{path} not readable (status {status})"));
    };
    // A private `.github` repo supplies no defaults.
    if private {
        return Defaults::found(Vec::new());
    }
    let (status, tree) = remote.gh_get(&format!("{path}/git/trees/HEAD?recursive=1"));
    tree.as_ref()
        .filter(|_| status == 200)
        .and_then(|found| found.get("tree"))
        .and_then(Value::as_array)
        .map_or_else(
            || Defaults::unread(format!("{path} files not readable (status {status})")),
            |items| {
                Defaults::found(
                    items
                        .iter()
                        .filter_map(|item| item.get("path").and_then(Value::as_str))
                        .map(str::to_owned)
                        .collect(),
                )
            },
        )
}

/// A boolean key of a 200 answer.
fn flag(status: u16, json: Option<&Value>, key: &str) -> Option<bool> {
    json.filter(|_| status == 200)
        .and_then(|found| found.get(key))
        .and_then(Value::as_bool)
}

fn has_file(names: &[String], file: &str) -> bool {
    PLACES.iter().any(|place| {
        let wanted = format!("{place}{file}");
        names.iter().any(|name| name.eq_ignore_ascii_case(&wanted))
    })
}

fn has_pr_template(names: &[String]) -> bool {
    has_file(names, "pull_request_template.md")
        || has_file(names, "pull_request_template.txt")
        || names.iter().any(|name| {
            let lower = name.to_lowercase();
            PLACES
                .iter()
                .any(|place| lower.starts_with(&format!("{place}pull_request_template/")))
        })
}

/// Every file of the issue template folder: any of them, Markdown templates too, hides the default ones.
fn template_files(names: &[String]) -> Vec<&str> {
    names
        .iter()
        .filter(|name| name.to_lowercase().starts_with(FORMS_FOLDER))
        .map(String::as_str)
        .collect()
}

/// What the check has found so far.
#[derive(Default)]
struct Findings {
    missing: Vec<String>,
    unread: Vec<String>,
}

impl Findings {
    /// `config.yml` turns blank issues off, and there are two forms that each set `needs-triage`.
    fn forms(&mut self, files: &[&str], text: impl Fn(&str) -> Option<String>) -> io::Result<()> {
        let blank_off = pattern(r"(?m)^blank_issues_enabled:[ \t]*false[ \t]*(?:#.*)?\r?$")?;
        let triage = pattern(
            r#"(?m)^labels:(?:[^\n]*[\[ \t,"']|[ \t]*\r?\n(?:[ \t]*-[^\n]*\n)*?[ \t]*-[ \t]*["']?)needs-triage(?:["', \t\]\r]|$)"#,
        )?;
        let mut config = false;
        let mut forms = 0_usize;
        for &name in files {
            let lower = name.to_lowercase();
            // Markdown templates are not forms: they count for nothing here.
            if !lower
                .rsplit_once('.')
                .is_some_and(|(_, extension)| matches!(extension, "yml" | "yaml"))
            {
                continue;
            }
            let is_config = lower.ends_with("/config.yml") || lower.ends_with("/config.yaml");
            if is_config {
                config = true;
            } else {
                forms += 1;
            }
            let Some(body) = text(name) else {
                self.unread.push(format!("{name} not readable"));
                continue;
            };
            if is_config && !blank_off.is_match(&body) {
                self.missing
                    .push(format!("{name} without blank_issues_enabled: false"));
            } else if !is_config && !triage.is_match(&body) {
                self.missing
                    .push(format!("{name} without the needs-triage label"));
            }
        }
        if !config {
            self.missing.push("issue template config.yml".to_owned());
        }
        if forms < MIN_FORMS {
            self.missing.push("issue forms (bug, feature)".to_owned());
        }
        Ok(())
    }

    /// Every community file, in the clone or else in the owner's defaults.
    fn files(
        &mut self,
        clone: &[TrackedFile],
        owner: Option<&str>,
        remote: Option<&dyn Remote>,
    ) -> io::Result<()> {
        let local: Vec<String> = clone.iter().map(|file| file.name.clone()).collect();
        let shared = defaults(owner, remote);
        let mut absent: Vec<&str> = HEALTH_FILES
            .into_iter()
            .filter(|file| !has_file(&local, file) && !has_file(&shared.names, file))
            .collect();
        if !has_pr_template(&local) && !has_pr_template(&shared.names) {
            absent.push("pull request template");
        }
        let own = template_files(&local);
        let inherited = template_files(&shared.names);
        if !own.is_empty() {
            self.forms(&own, |name| {
                clone
                    .iter()
                    .find(|file| file.name == name)
                    .map(|file| file.text.clone())
            })?;
        } else if let (false, Some(owner), Some(remote)) = (inherited.is_empty(), owner, remote) {
            self.forms(&inherited, |name| {
                remote.gh_raw(&format!("repos/{owner}/.github/contents/{name}"))
            })?;
        } else {
            absent.push("issue forms");
        }
        match shared.unread {
            // What the clone lacks is missing only when the owner's defaults were read.
            Some(why) if !absent.is_empty() => self
                .unread
                .push(format!("not in the clone: {} ({why})", absent.join(", "))),
            _ => self.missing.extend(absent.into_iter().map(str::to_owned)),
        }
        Ok(())
    }

    /// Private vulnerability reporting of a public repo; a private repo cannot have it, so it follows the switch.
    fn reporting(&mut self, slug: &str, remote: &dyn Remote) -> &'static str {
        let (status, meta) = remote.gh_get(&format!("repos/{slug}"));
        let Some(private) = flag(status, meta.as_ref(), "private") else {
            self.unread.push(format!(
                "private vulnerability reporting: repos/{slug} not readable (status {status})"
            ));
            return "";
        };
        if private {
            return "private vulnerability reporting follows the switch";
        }
        let (status, found) =
            remote.gh_get(&format!("repos/{slug}/private-vulnerability-reporting"));
        match flag(status, found.as_ref(), "enabled") {
            Some(true) => return "private vulnerability reporting on",
            Some(false) => self
                .missing
                .push("private vulnerability reporting".to_owned()),
            None => self.unread.push(format!(
                "private vulnerability reporting not readable (status {status})"
            )),
        }
        ""
    }
}

/// Community files (the clone's, else the owner's defaults), blank issues off and private vulnerability reporting.
///
/// `remote` is `None` when offline: what only GitHub can answer is then `unknown`.
pub fn community_files(repo: &Path, remote: Option<&dyn Remote>) -> io::Result<Outcome> {
    let slug = slug_of(repo)?;
    let owner = slug
        .as_deref()
        .and_then(|slug| slug.split_once('/'))
        .map(|(owner, _)| owner);
    let mut found = Findings::default();
    found.files(&tracked_text(repo)?, owner, remote)?;
    let mut note = "";
    match (slug.as_deref(), remote) {
        (Some(slug), Some(remote)) => note = found.reporting(slug, remote),
        (None, _) => found.unread.push("no GitHub origin url".to_owned()),
        (_, None) => found
            .unread
            .push("offline: private vulnerability reporting not read".to_owned()),
    }
    let Findings {
        mut missing,
        unread,
    } = found;
    Ok(if !missing.is_empty() {
        missing.extend(unread);
        Outcome::fail(format!("missing or off: {}", missing.join(", ")))
    } else if !unread.is_empty() {
        Outcome::unknown(unread.join("; "))
    } else {
        Outcome::ok(format!("all present; {note}"))
    })
}
