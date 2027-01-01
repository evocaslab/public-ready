//! `licensing`: the licence layout of a public tool repo.
//!
//! Code and schemas `MIT OR Apache-2.0`, the name and logo reserved in `TRADEMARKS.md`, a `REUSE.toml` that
//! `reuse lint` accepts, a DCO line for contributors, the copyright held by the repo's owner and no brand files in
//! a published package. A repo with no root package manifest, or with `LICENSE-CONTENT.md` (a content site), has
//! another layout and passes. A missing `reuse` tool is `unknown`, never a pass.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::Outcome;
use crate::git::{base_name, pattern, slug_of};

/// A root file of these names makes the repo a tool repo.
const MANIFESTS: [&str; 3] = ["Cargo.toml", "package.json", "pyproject.toml"];

/// The files the layout needs at the root.
const REQUIRED: [&str; 4] = [
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "TRADEMARKS.md",
    "REUSE.toml",
];

/// `licensing` with the `reuse` tool from `PATH`.
pub fn licensing(repo: &Path) -> io::Result<Outcome> {
    licensing_with(repo, Path::new("reuse"))
}

/// [`licensing`] with the `reuse` program named (a test passes a fake).
pub fn licensing_with(repo: &Path, reuse: &Path) -> io::Result<Outcome> {
    let is_tool = MANIFESTS.iter().any(|name| repo.join(name).is_file());
    if !is_tool || repo.join("LICENSE-CONTENT.md").is_file() {
        return Ok(Outcome::ok(
            "not a tool repo: the tool layout is not required",
        ));
    }
    let mut problems: Vec<String> = REQUIRED
        .iter()
        .filter(|name| !repo.join(name).is_file())
        .map(|name| format!("no {name}"))
        .collect();
    if !has_dco_line(repo) {
        problems.push("no DCO sign-off line in CONTRIBUTING.md".to_owned());
    }
    if let Some(problem) = holder_problem(repo)? {
        problems.push(problem);
    }
    if repo.join("brand").is_dir() {
        problems.extend(brand_in_packages(repo)?);
    }
    // Without `REUSE.toml` the lint has nothing to add to the line above.
    let mut not_checked = None;
    if repo.join("REUSE.toml").is_file() {
        match run_lint(repo, reuse) {
            Ok(true) => {}
            Ok(false) => problems.push("`reuse lint` fails".to_owned()),
            Err(why) => not_checked = Some(why),
        }
    }
    Ok(if !problems.is_empty() {
        Outcome::fail(problems.join("; "))
    } else if let Some(why) = not_checked {
        Outcome::unknown(why)
    } else {
        Outcome::ok("MIT OR Apache-2.0, TRADEMARKS.md, DCO and `reuse lint`")
    })
}

/// Whether `reuse lint` passes; `Err` says why it gave no answer.
fn run_lint(repo: &Path, program: &Path) -> Result<bool, String> {
    let mut command = Command::new(program);
    command.arg("lint").current_dir(repo);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let done = command.output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "reuse is not installed".to_owned()
        } else {
            format!("could not run reuse: {error}")
        }
    })?;
    match done.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        Some(code) => Err(format!("reuse exited {code}")),
        None => Err("reuse was stopped by a signal".to_owned()),
    }
}

/// Whether `CONTRIBUTING.md` asks for a sign-off.
fn has_dco_line(repo: &Path) -> bool {
    fs::read_to_string(repo.join("CONTRIBUTING.md")).is_ok_and(|text| {
        text.contains("Signed-off-by") || text.contains("Developer Certificate of Origin")
    })
}

/// Letters and digits in lower case, so `EvoCASLab` is the owner `evocaslab`.
fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The copyright holder of `LICENSE-MIT` must be the repo owner, never a person: the line is public for good.
/// The holder is not printed. A repo with no `LICENSE-MIT` is already a problem, so it is not reported twice.
fn holder_problem(repo: &Path) -> io::Result<Option<String>> {
    let Ok(text) = fs::read_to_string(repo.join("LICENSE-MIT")) else {
        return Ok(None);
    };
    // `(c)` or a year, so a wrapped disclaimer line (`COPYRIGHT HOLDERS BE LIABLE`) is no copyright line.
    let line = pattern(concat!(
        r"(?mi)^\s*Copyright\s+",
        r"(?:(?:\(c\)|©)\s*(?:\d{4}(?:\s*-\s*\d{4})?,?\s+)?|\d{4}(?:\s*-\s*\d{4})?,?\s+)",
        r"(.+?)\s*$",
    ))?;
    let Some(holder) = line.captures(&text).and_then(|caps| caps.get(1)) else {
        return Ok(Some("no copyright line in LICENSE-MIT".to_owned()));
    };
    let owner = match slug_of(repo)? {
        Some(slug) => slug.split('/').next().unwrap_or(&slug).to_owned(),
        None => repo.parent().map_or_else(String::new, base_name),
    };
    Ok((plain(holder.as_str()) != plain(&owner))
        .then(|| "the copyright holder in LICENSE-MIT is not the repo owner".to_owned()))
}

/// Root packages that would publish `brand/`.
fn brand_in_packages(repo: &Path) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    if let Ok(text) = fs::read_to_string(repo.join("Cargo.toml")) {
        let manifest: toml::Table = text.parse().map_err(io::Error::other)?;
        if let Some(package) = manifest.get("package").and_then(toml::Value::as_table) {
            let listed = |key: &str| {
                package
                    .get(key)
                    .and_then(toml::Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(toml::Value::as_str)
                            .any(|entry| entry.trim_start_matches('/').starts_with("brand"))
                    })
            };
            // An `include` list decides alone; without one `exclude` has to name the folder.
            let ships = listed("include").unwrap_or_else(|| listed("exclude") != Some(true));
            // `publish = false` (or an empty list) is never published.
            let private = package.get("publish").is_some_and(|publish| {
                publish.as_bool() == Some(false) || publish.as_array().is_some_and(Vec::is_empty)
            });
            if !private && ships {
                problems.push("Cargo.toml publishes brand/".to_owned());
            }
        }
    }
    if let Ok(text) = fs::read_to_string(repo.join("package.json")) {
        let manifest: Value = serde_json::from_str(&text).map_err(io::Error::other)?;
        let private = manifest.get("private").and_then(Value::as_bool) == Some(true);
        let ships = manifest
            .get("files")
            .and_then(Value::as_array)
            .is_none_or(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .any(|entry| entry.trim_start_matches("./").starts_with("brand"))
            });
        if !private && ships {
            problems.push("package.json publishes brand/".to_owned());
        }
    }
    if let Ok(text) = fs::read_to_string(repo.join("pyproject.toml")) {
        let manifest: toml::Table = text.parse().map_err(io::Error::other)?;
        // Build backends differ in how they exclude a folder; a project that never names it cannot exclude it.
        if manifest.contains_key("project") && !text.contains("brand") {
            problems.push("pyproject.toml does not exclude brand/".to_owned());
        }
    }
    Ok(problems)
}
