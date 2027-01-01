//! The checks that reach outside the clone: `ommascan-scan`, `public-profile`, `registry-plan`,
//! `github-description`, `github-settings`, `old-runs` and `docs-site` (`community-files` is in
//! [`checks_community`](crate::checks_community) and reads GitHub through the same [`Remote`]).
//!
//! What they read besides the clone comes from the command line, never from this crate: `--registry DIR` (a folder
//! with `shared/*.yaml`, optional `private/*.yaml` and `security-allow.yaml`), `--scanner FILE` and `--rules DIR` (the
//! external scanner), and the network through the [`Remote`] trait, so tests never touch GitHub. A missing input
//! prints `unknown`, never a pass.
//!
//! The registry files are read by a small line parser ([`registry_entries`]): it understands `repos:` lists of
//! scalar keys, quoted values and `>`/`|` block scalars, and ignores nested values and anchors. That is all the
//! checks need (`url`, `description`, `vulnerable-by-design`); a fuller YAML reader is a later step.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value};

use crate::checks::shown;
use crate::checks_community::community_files;
use crate::git::{TrackedFile, git_output, lines_matching, pattern, slug_of, tracked_text};
use crate::{Options, Outcome};

/// The org docs site every repo's page lives under (public-repo-standard rule 12).
pub const DOCS_ROOT: &str = "https://docs.evocaslab.com";

const HTTP_OK: u16 = 200;

/// A placeholder description says nothing about the repo: what an extraction or a quick `gh repo create` leaves.
const GENERIC_DESCRIPTION: &str = r"(?i)^(?:shared internal library\b.*|internal library\b.*|todo|tbd|wip|test|description|my (?:project|repo)|(?:a |the )?(?:new |empty )?(?:repo|repository|project|library|lib)\.?)$";

/// A description shorter than this many words says too little.
const MIN_DESCRIPTION_WORDS: usize = 3;

/// Turned on right after the visibility switch: a private repo on the free plan cannot have them.
const AFTER_SWITCH: &str = "secret scanning, push protection and a ruleset follow the switch";

/// What the checks read from the network: GitHub's API and one HTTPS status. Injected so tests run offline.
pub trait Remote: fmt::Debug + Send + Sync {
    /// GET `path` of the GitHub API: (HTTP status, parsed JSON). Status 0 when the tool is unusable.
    fn gh_get(&self, path: &str) -> (u16, Option<Value>);

    /// GET the raw bytes of a GitHub contents `path` as text, or `None` when it cannot be read. The default reads
    /// nothing.
    fn gh_raw(&self, _path: &str) -> Option<String> {
        None
    }

    /// GET an https `url` once without following redirects: the HTTP status, or 0 when nothing answers.
    fn http_status(&self, url: &str) -> u16;

    /// (`owner/repo`, description) of every public repo of `owner`, or `None` when the list cannot be read. The
    /// default reads nothing, so a fake network that does not model it makes `descriptions` print `unknown`.
    fn public_repos(&self, _owner: &str) -> Option<Vec<(String, String)>> {
        None
    }

    /// Mirror-clone `url` (every ref the host serves) into the new folder `into`; false when it cannot. The
    /// default clones nothing, so `client-names` stays `unknown` with a fake network that does not model it.
    fn mirror(&self, _url: &str, _into: &Path) -> bool {
        false
    }
}

/// The real network: `gh api -i` and `curl`; both missing or failing give status 0.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveRemote;

impl Remote for LiveRemote {
    fn mirror(&self, url: &str, into: &Path) -> bool {
        let Some(target) = into.to_str() else {
            return false;
        };
        // `--` keeps a url that starts with a dash from being read as an option.
        git_output(
            Path::new("."),
            &["clone", "--quiet", "--mirror", "--", url, target],
        )
        .is_ok_and(|output| output.status.success())
    }

    fn gh_get(&self, path: &str) -> (u16, Option<Value>) {
        let Ok(output) = Command::new("gh").args(["api", "-i", path]).output() else {
            return (0, None);
        };
        let text = String::from_utf8_lossy(&output.stdout);
        let (head, body) = text
            .split_once("\r\n\r\n")
            .or_else(|| text.split_once("\n\n"))
            .unwrap_or_else(|| (text.as_ref(), ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|word| word.parse().ok())
            .unwrap_or(0);
        let json = if body.trim().is_empty() {
            None
        } else {
            serde_json::from_str(body).ok()
        };
        (status, json)
    }

    fn gh_raw(&self, path: &str) -> Option<String> {
        let output = Command::new("gh")
            .args(["api", "-H", "Accept: application/vnd.github.raw+json", path])
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        String::from_utf8(output.stdout).ok()
    }

    fn http_status(&self, url: &str) -> u16 {
        if !url.starts_with("https://") {
            return 0;
        }
        let Ok(output) = Command::new("curl")
            .args([
                "-s",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--max-time",
                "10",
                "-A",
                "hq-public-ready",
                url,
            ])
            .output()
        else {
            return 0;
        };
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .unwrap_or(0)
    }

    fn public_repos(&self, owner: &str) -> Option<Vec<(String, String)>> {
        let output = Command::new("gh")
            .args([
                "repo",
                "list",
                owner,
                "-L",
                "500",
                "--visibility",
                "public",
                "--json",
                "nameWithOwner,description",
            ])
            .output()
            .ok()?;
        let Value::Array(rows) = serde_json::from_slice(&output.stdout).ok()? else {
            return None;
        };
        let text = |row: &Value, key: &str| -> String {
            row.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Some(
            rows.iter()
                .map(|row| (text(row, "nameWithOwner"), text(row, "description")))
                .collect(),
        )
    }
}

/// Run one of this module's checks by id; `None` when the id is not one of them.
///
/// `--offline` makes the four network checks `unknown` without reading anything.
#[must_use]
pub fn run(id: &str, repo: &Path, options: &Options) -> Option<io::Result<Outcome>> {
    let live = LiveRemote;
    let remote: &dyn Remote = options.remote.as_deref().unwrap_or(&live);
    let registry = options.registry.as_deref();
    let network = [
        "github-description",
        "github-settings",
        "old-runs",
        "docs-site",
    ];
    if options.offline && network.contains(&id) {
        return Some(Ok(Outcome::unknown("offline: not read")));
    }
    Some(match id {
        "ommascan-scan" | "bulwark-scan" => ommascan_scan(repo),
        "public-profile" => public_profile(
            repo,
            registry,
            options.scanner.as_deref(),
            options.rules.as_deref(),
        ),
        "registry-plan" => registry_plan(repo, registry),
        "github-description" => github_description(repo, registry, remote),
        "github-settings" => github_settings(repo, registry, remote),
        "old-runs" => old_runs(repo, remote),
        "docs-site" => docs_site(repo, remote),
        "community-files" => community_files(repo, (!options.offline).then_some(remote)),
        _ => return None,
    })
}

/// One registry entry: its top-level scalar keys.
pub type Entry = BTreeMap<String, String>;

/// A value without its quotes or trailing comment.
fn clean_value(raw: &str) -> String {
    let value = raw.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            return rest
                .split_once(quote)
                .map_or(rest, |(inside, _)| inside)
                .to_owned();
        }
    }
    value
        .split_once(" #")
        .map_or(value, |(before, _)| before)
        .trim()
        .to_owned()
}

/// Spaces before the first non-space character.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The entries of the `repos:` list in one registry file (scalar keys only).
fn parse_entries(text: &str) -> Vec<Entry> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Option<Entry> = None;
    let mut in_repos = false;
    let mut list_indent: Option<usize> = None;
    let mut entry_indent: Option<usize> = None;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        index += 1;
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let indent = indent_of(line);
        if indent == 0 && !body.starts_with("- ") {
            entries.extend(current.take());
            in_repos = body == "repos:";
            list_indent = None;
            entry_indent = None;
            continue;
        }
        if !in_repos {
            continue;
        }
        let (key_indent, content) = if let Some(rest) = body.strip_prefix("- ") {
            if *list_indent.get_or_insert(indent) != indent {
                continue;
            }
            entries.extend(current.take());
            current = Some(Entry::new());
            let content = rest.trim_start();
            let column = indent + body.len() - content.len();
            entry_indent = Some(column);
            (column, content)
        } else {
            (indent, body)
        };
        let Some(entry) = current.as_mut() else {
            continue;
        };
        if entry_indent != Some(key_indent) {
            continue;
        }
        let Some((key, value)) = content
            .split_once(": ")
            .or_else(|| content.strip_suffix(':').map(|key| (key, "")))
        else {
            continue;
        };
        let value = value.trim();
        let text = if value.starts_with(['>', '|']) {
            let mut parts: Vec<&str> = Vec::new();
            while index < lines.len()
                && (lines[index].trim().is_empty() || indent_of(lines[index]) > key_indent)
            {
                parts.push(lines[index].trim());
                index += 1;
            }
            parts.join(" ").trim().to_owned()
        } else {
            clean_value(value)
        };
        entry.insert(key.trim().trim_matches(['"', '\'']).to_owned(), text);
    }
    entries.extend(current);
    entries
}

/// (lower-case `owner/repo`, entry) of every repo in the `*.yaml` files of `folder`; a missing folder has none.
pub fn registry_entries(folder: &Path) -> io::Result<Vec<(String, Entry)>> {
    let Ok(listing) = fs::read_dir(folder) else {
        return Ok(Vec::new());
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .map(|item| item.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    paths.sort();
    let url = pattern(r"github\.com[:/]([^/]+/[^/]+?)(?:\.git)?/?$")?;
    let mut found = Vec::new();
    for path in paths {
        for entry in parse_entries(&fs::read_to_string(&path)?) {
            let slug = entry
                .get("url")
                .and_then(|text| url.captures(text))
                .and_then(|caps| caps.get(1))
                .map(|slug| slug.as_str().to_lowercase());
            if let Some(slug) = slug {
                found.push((slug, entry));
            }
        }
    }
    Ok(found)
}

/// True when a registry entry for `slug` has `vulnerable-by-design: <reason>` (a lab with planted bugs).
pub fn is_lab(registry: Option<&Path>, slug: Option<&str>) -> io::Result<bool> {
    let (Some(registry), Some(slug)) = (registry, slug) else {
        return Ok(false);
    };
    let wanted = slug.to_lowercase();
    for folder in ["shared", "private"] {
        let lab = registry_entries(&registry.join(folder))?
            .iter()
            .any(|(found, entry)| {
                *found == wanted
                    && entry
                        .get("vulnerable-by-design")
                        .is_some_and(|reason| !reason.is_empty())
            });
        if lab {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Find ommascan (or its old name, bulwark, which a consumer repo may still carry) in a workflow, hook, justfile or
/// `just/*.just`; else unknown (a manual scan leaves no trace). The old id `bulwark-scan` still selects this check.
pub fn ommascan_scan(repo: &Path) -> io::Result<Outcome> {
    let wired = pattern(r"^(?:\.github/workflows/.*\.ya?ml|just/[^/]+\.just)$")?;
    let files: Vec<TrackedFile> = tracked_text(repo)?
        .into_iter()
        .filter(|file| {
            wired.is_match(&file.name)
                || file.name == ".pre-commit-config.yaml"
                || file.name == "justfile"
        })
        .collect();
    let hits = lines_matching(&files, &pattern(r"(?i)ommascan|bulwark")?);
    if hits.is_empty() {
        Ok(Outcome::unknown(
            "no ommascan in a workflow, hook or justfile: run it by hand and record the result",
        ))
    } else {
        Ok(Outcome::ok(shown(&hits)))
    }
}

const FINDING_ID_KEYS: [&str; 6] = ["rule_id", "advisory_id", "rule", "ruleId", "RuleID", "id"];
const FINDING_PATH_KEYS: [&str; 3] = ["path", "file", "file_path"];

/// Order severities worst-first so the most urgent findings appear in the named summary.
fn severity_rank(severity: &str) -> u8 {
    match severity.to_ascii_lowercase().as_str() {
        "critical" => 0,
        "high" => 1,
        "medium" | "moderate" => 2,
        "low" => 3,
        "info" | "informational" | "note" => 4,
        _ => 5,
    }
}

/// First non-empty string among `keys` on `item`, with control characters removed, or `?`.
fn clean_field(item: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| {
            let raw = item.get(*key).and_then(Value::as_str)?;
            let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
            (!clean.trim().is_empty()).then_some(clean)
        })
        .unwrap_or_else(|| "?".to_owned())
}

/// Run the scanner with the `public` preset (rules, history secrets, workflow lint, advisories); any finding fails.
///
/// `scanner` and `rules` come from `--scanner` and `--rules`; without both the check is `unknown`. A registry
/// `security-allow.yaml` is passed on with the repo's slug. A lab (`vulnerable-by-design`) has its findings expected.
pub fn public_profile(
    repo: &Path,
    registry: Option<&Path>,
    scanner: Option<&Path>,
    rules: Option<&Path>,
) -> io::Result<Outcome> {
    let (Some(scanner), Some(rules)) = (scanner, rules.filter(|path| path.is_dir())) else {
        return Ok(Outcome::unknown(
            "no --scanner binary or --rules directory (a build of the scanner and its rules)",
        ));
    };
    let scanner = if scanner.components().count() > 1 {
        std::path::absolute(scanner)?
    } else {
        scanner.to_path_buf()
    };
    let rules = std::path::absolute(rules)?;
    let slug = slug_of(repo)?;
    let mut command = Command::new(scanner);
    command
        .args(["scan", "static"])
        .arg(repo)
        .arg("--rules")
        .arg(rules)
        .args(["--preset", "public", "--format", "result"])
        .current_dir(repo);
    if let (Some(registry), Some(slug)) = (registry, slug.as_deref()) {
        let allow = std::path::absolute(registry.join("security-allow.yaml"))?;
        if allow.is_file() {
            // Accepted advisories (reason and expiry each) for this repo; secrets can never be listed there.
            command
                .arg("--osv-allow")
                .arg(allow)
                .args(["--repo", &slug.to_lowercase()]);
        }
    }
    let done = command.output()?;
    let parsed: Option<Value> = serde_json::from_slice(&done.stdout).ok();
    let Some(findings) = parsed
        .as_ref()
        .and_then(|json| json.get("findings"))
        .and_then(Value::as_array)
    else {
        let stderr = String::from_utf8_lossy(&done.stderr);
        let last = stderr.trim().lines().last().unwrap_or("no output");
        return Ok(Outcome::unknown(format!("scanner gave no result: {last}")));
    };
    if findings.is_empty() {
        return Ok(Outcome::ok("preset public: no findings"));
    }
    if is_lab(registry, slug.as_deref())? {
        // Planted bugs are the point; a real secret still fails history-secrets, which has no exception.
        return Ok(Outcome::ok(format!(
            "vulnerable-by-design: {} expected finding(s), not judged here",
            findings.len()
        )));
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut items: Vec<(u8, String, String)> = Vec::with_capacity(findings.len());
    for item in findings {
        let severity = item
            .get("severity")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .unwrap_or("unknown");
        *counts.entry(severity).or_insert(0) += 1;
        let id = clean_field(item, &FINDING_ID_KEYS);
        let path = clean_field(item, &FINDING_PATH_KEYS);
        items.push((severity_rank(severity), id, path));
    }
    items.sort();
    let named: Vec<String> = items
        .into_iter()
        .map(|(_, id, path)| format!("{id} ({path})"))
        .collect();
    let summary: Vec<String> = counts.iter().map(|(k, v)| format!("{k} {v}")).collect();
    Ok(Outcome::fail(format!(
        "{} finding(s): {}: {}",
        findings.len(),
        summary.join(", "),
        shown(&named)
    )))
}

/// One parsed root manifest, or `Invalid` when a known root manifest does not parse.
enum RootManifest {
    PackageJson(Map<String, Value>),
    Pyproject(toml::Table),
    Cargo(toml::Table),
    Invalid,
}

/// Parse a root manifest (`package.json`, `pyproject.toml` or `Cargo.toml`), or `None` otherwise.
fn parse_manifest(name: &str, text: &str) -> Option<RootManifest> {
    Some(match name {
        "package.json" => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => RootManifest::PackageJson(map),
            _ => RootManifest::Invalid,
        },
        "pyproject.toml" => text
            .parse::<toml::Table>()
            .map_or(RootManifest::Invalid, RootManifest::Pyproject),
        "Cargo.toml" => text
            .parse::<toml::Table>()
            .map_or(RootManifest::Invalid, RootManifest::Cargo),
        _ => return None,
    })
}

/// Tell whether a parsed root manifest describes a package (a workspace root publishes nothing).
fn describes_package(manifest: &RootManifest) -> bool {
    match manifest {
        RootManifest::PackageJson(_) => true,
        RootManifest::Pyproject(table) => table.get("project").is_some_and(toml::Value::is_table),
        RootManifest::Cargo(table) => table.get("package").is_some_and(toml::Value::is_table),
        RootManifest::Invalid => false,
    }
}

fn non_empty_str(text: &str) -> bool {
    !text.trim().is_empty()
}

fn is_non_empty_toml_str(item: &toml::Value) -> bool {
    item.as_str().is_some_and(non_empty_str)
}

fn is_license_classifier(item: &toml::Value) -> bool {
    item.as_str().is_some_and(|s| s.starts_with("License ::"))
}

/// Whether a JSON `license` value (or `licenses` entry) names a license.
fn json_license_value(value: &Value) -> bool {
    match value {
        Value::String(text) => non_empty_str(text),
        Value::Object(map) => map
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(non_empty_str),
        _ => false,
    }
}

/// Whether a `package.json` declares a top-level `license` or `licenses`.
fn package_json_has_license(map: &Map<String, Value>) -> bool {
    map.get("license").is_some_and(json_license_value)
        || map
            .get("licenses")
            .and_then(Value::as_array)
            .is_some_and(|list| list.iter().any(json_license_value))
}

/// Whether a `pyproject.toml` `project.license` value names a license (SPDX string or table).
fn pyproject_license_field(value: &toml::Value) -> bool {
    match value {
        toml::Value::String(text) => non_empty_str(text),
        toml::Value::Table(table) => ["text", "file"].iter().any(|key| {
            table
                .get(*key)
                .and_then(toml::Value::as_str)
                .is_some_and(non_empty_str)
        }),
        _ => false,
    }
}

/// Whether a `pyproject.toml` declares a license under `[project]`.
fn pyproject_has_license(table: &toml::Table) -> bool {
    let Some(project) = table.get("project").and_then(toml::Value::as_table) else {
        return false;
    };
    let has_license = project.get("license").is_some_and(pyproject_license_field);
    let has_files = project
        .get("license-files")
        .and_then(toml::Value::as_array)
        .is_some_and(|list| list.iter().any(is_non_empty_toml_str));
    let has_classifier = project
        .get("classifiers")
        .and_then(toml::Value::as_array)
        .is_some_and(|list| list.iter().any(is_license_classifier));
    let is_dynamic = project
        .get("dynamic")
        .and_then(toml::Value::as_array)
        .is_some_and(|list| list.iter().any(|item| item.as_str() == Some("license")));
    has_license || has_files || has_classifier || is_dynamic
}

/// Whether a `Cargo.toml` `package.license` or `package.license-file` value declares or inherits one.
fn cargo_license_field(value: &toml::Value) -> bool {
    match value {
        toml::Value::String(text) => non_empty_str(text),
        toml::Value::Table(table) => table.get("workspace") == Some(&toml::Value::Boolean(true)),
        _ => false,
    }
}

/// Whether a `Cargo.toml` declares `package.license` or `package.license-file`.
fn cargo_has_license(table: &toml::Table) -> bool {
    let Some(package) = table.get("package").and_then(toml::Value::as_table) else {
        return false;
    };
    ["license", "license-file"]
        .iter()
        .any(|key| package.get(*key).is_some_and(cargo_license_field))
}

/// Whether a parsed root manifest declares a license in its format's own fields.
fn declares_license(manifest: &RootManifest) -> bool {
    match manifest {
        RootManifest::PackageJson(map) => package_json_has_license(map),
        RootManifest::Pyproject(table) => pyproject_has_license(table),
        RootManifest::Cargo(table) => cargo_has_license(table),
        RootManifest::Invalid => false,
    }
}

/// The `shared` registry entry of the clone.
///
/// The entry matches the origin's `owner/repo` or the clone's path (`<owner>/<repo>`): after a GitHub rename the
/// registry url still redirects, but a sync may rewrite origin to the new name.
pub fn registry_entry(repo: &Path, registry: &Path) -> io::Result<Option<Entry>> {
    let mut names: Vec<String> = Vec::new();
    if let Some(slug) = slug_of(repo)? {
        names.push(slug.to_lowercase());
    }
    let owner = repo
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned());
    let name = repo
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    if let (Some(owner), Some(name)) = (owner, name) {
        names.push(format!("{owner}/{name}").to_lowercase());
    }
    Ok(registry_entries(&registry.join("shared"))?
        .into_iter()
        .find(|(slug, _)| names.contains(slug))
        .map(|(_, entry)| entry))
}

/// Require a [`registry_entry`] with a description, and a license in each root manifest.
pub fn registry_plan(repo: &Path, registry: Option<&Path>) -> io::Result<Outcome> {
    let Some(registry) = registry else {
        return Ok(Outcome::unknown("no --registry folder"));
    };
    let entry = registry_entry(repo, registry)?;
    let mut problems: Vec<String> = Vec::new();
    match entry {
        None => problems.push("no entry in registry/shared".to_owned()),
        Some(entry)
            if entry
                .get("description")
                .is_none_or(|text| text.trim().is_empty()) =>
        {
            problems.push("registry entry has no description".to_owned());
        }
        Some(_) => {}
    }
    // A workspace root (a pyproject.toml with no [project], a Cargo.toml with no [package]) describes no package,
    // so it has no license field to declare; its members are the manifests that carry one.
    let mut manifests = 0_usize;
    for file in tracked_text(repo)? {
        let Some(manifest) = parse_manifest(&file.name, &file.text) else {
            continue;
        };
        if matches!(manifest, RootManifest::Invalid) {
            problems.push(format!("{} does not parse", file.name));
            continue;
        }
        if describes_package(&manifest) {
            manifests += 1;
            if !declares_license(&manifest) {
                problems.push(format!("{} declares no license", file.name));
            }
        }
    }
    if problems.is_empty() {
        Ok(Outcome::ok(format!(
            "registry entry and {manifests} manifest(s)"
        )))
    } else {
        Ok(Outcome::fail(problems.join("; ")))
    }
}

/// Why a GitHub description is not fit for a public repo, or `None` when it is.
///
/// Empty, a placeholder, the bare repo name, or under three words fails; so does a description that differs from
/// the registry entry's `description:` when that one is set (one sentence, two places).
pub fn description_problem(
    description: &str,
    repo_name: &str,
    registry: &str,
) -> io::Result<Option<String>> {
    let text = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(Some("empty".to_owned()));
    }
    let squash = pattern(r"[-_\s.:]+")?;
    let squashed = |word: &str| squash.replace_all(&word.to_lowercase(), "").into_owned();
    if pattern(GENERIC_DESCRIPTION)?.is_match(&text) || squashed(&text) == squashed(repo_name) {
        return Ok(Some(format!("generic ('{text}')")));
    }
    if text.split_whitespace().count() < MIN_DESCRIPTION_WORDS {
        return Ok(Some(format!(
            "too short ('{text}'): one sentence on what it is and for whom"
        )));
    }
    let wanted = registry.split_whitespace().collect::<Vec<_>>().join(" ");
    if !wanted.is_empty()
        && text.trim_end_matches('.').to_lowercase() != wanted.trim_end_matches('.').to_lowercase()
    {
        return Ok(Some(
            "differs from the registry description: set the same sentence in both".to_owned(),
        ));
    }
    Ok(None)
}

/// The shared registry entry's `description:` for `slug`, or an empty string.
pub fn registry_description(registry: Option<&Path>, slug: &str) -> io::Result<String> {
    let Some(registry) = registry else {
        return Ok(String::new());
    };
    let wanted = slug.to_lowercase();
    Ok(registry_entries(&registry.join("shared"))?
        .into_iter()
        .find(|(found, _)| *found == wanted)
        .and_then(|(_, entry)| entry.get("description").cloned())
        .unwrap_or_default())
}

/// The repo's GitHub metadata, or an `unknown` outcome when it cannot be read.
fn repo_info(remote: &dyn Remote, slug: &str) -> Result<Map<String, Value>, Outcome> {
    let (status, meta) = remote.gh_get(&format!("repos/{slug}"));
    match meta {
        Some(Value::Object(info)) if status == HTTP_OK && !info.is_empty() => Ok(info),
        _ => Err(Outcome::unknown(format!(
            "repos/{slug} not readable (status {status})"
        ))),
    }
}

/// Rule 9: the GitHub description is one real sentence, the same as the registry's (no placeholder, not empty).
pub fn github_description(
    repo: &Path,
    registry: Option<&Path>,
    remote: &dyn Remote,
) -> io::Result<Outcome> {
    let Some(slug) = slug_of(repo)? else {
        return Ok(Outcome::unknown("no GitHub origin url"));
    };
    let info = match repo_info(remote, &slug) {
        Ok(info) => info,
        Err(outcome) => return Ok(outcome),
    };
    let description = info
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let repo_name = slug.rsplit('/').next().unwrap_or_default();
    let wanted = registry_description(registry, &slug)?;
    Ok(
        match description_problem(description, repo_name, &wanted)? {
            Some(problem) => Outcome::fail(format!(
                "description {problem}; fix: gh repo edit {slug} --description '...'"
            )),
            None => Outcome::ok(description),
        },
    )
}

fn truthy(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}

/// Dependabot alerts and SHA pinning of a private repo, the settings it can carry before the switch.
fn private_settings(slug: &str, remote: &dyn Remote) -> Outcome {
    let mut missing: Vec<&str> = Vec::new();
    match remote
        .gh_get(&format!("repos/{slug}/vulnerability-alerts"))
        .0
    {
        404 => missing.push("Dependabot alerts"),
        204 => {}
        other => {
            return Outcome::unknown(format!(
                "private: Dependabot alerts not readable (status {other})"
            ));
        }
    }
    let (status, perms) = remote.gh_get(&format!("repos/{slug}/actions/permissions"));
    let Some(perm) = perms
        .as_ref()
        .and_then(Value::as_object)
        .filter(|perm| !perm.is_empty())
    else {
        return Outcome::unknown(format!(
            "private: Actions permissions not readable (status {status})"
        ));
    };
    if status != HTTP_OK {
        return Outcome::unknown(format!(
            "private: Actions permissions not readable (status {status})"
        ));
    }
    if truthy(perm.get("enabled")) && !truthy(perm.get("sha_pinning_required")) {
        missing.push("SHA pinning for Actions");
    }
    if missing.is_empty() {
        Outcome::ok(format!(
            "private: Dependabot alerts and SHA pinning on; {AFTER_SWITCH}"
        ))
    } else {
        Outcome::fail(format!("private, off: {}", missing.join(", ")))
    }
}

/// The fork approval policy a public repo with Actions needs: every external contributor's run waits for approval.
const FORK_APPROVAL: &str = "all_external_contributors";

/// Whether fork pull requests of `slug` wait for approval, or `None` with the status when that cannot be read.
fn fork_approval(slug: &str, remote: &dyn Remote) -> Result<bool, u16> {
    let (status, found) = remote.gh_get(&format!(
        "repos/{slug}/actions/permissions/fork-pr-contributor-approval"
    ));
    found
        .as_ref()
        .filter(|_| status == HTTP_OK)
        .and_then(|json| json.get("approval_policy"))
        .and_then(Value::as_str)
        .map(|policy| policy == FORK_APPROVAL)
        .ok_or(status)
}

/// What one GitHub setting endpoint answered.
enum Setting {
    On,
    Off,
    Unread(u16),
}

/// Whether a GitHub rulesets list has an active ruleset targeting branches.
fn has_active_branch_ruleset(list: &[Value]) -> bool {
    list.iter().any(|entry| {
        entry.get("enforcement").and_then(Value::as_str) == Some("active")
            && entry.get("target").and_then(Value::as_str) == Some("branch")
    })
}

/// Branch protection or a ruleset on `branch`; an unreadable endpoint cannot prove both are off.
fn check_protection(
    slug: &str,
    branch: &str,
    remote: &dyn Remote,
    missing: &mut Vec<&'static str>,
    unread: &mut Vec<String>,
) {
    let protection = match remote
        .gh_get(&format!("repos/{slug}/branches/{branch}/protection"))
        .0
    {
        HTTP_OK => Setting::On,
        404 => Setting::Off,
        status => Setting::Unread(status),
    };
    let (rulesets_status, rulesets) = remote.gh_get(&format!("repos/{slug}/rulesets"));
    let ruleset = match (rulesets_status, &rulesets) {
        (HTTP_OK, Some(Value::Array(list))) if has_active_branch_ruleset(list) => Setting::On,
        (HTTP_OK, Some(Value::Array(_))) | (404, _) => Setting::Off,
        (status, _) => Setting::Unread(status),
    };
    match (protection, ruleset) {
        (Setting::On, _) | (_, Setting::On) => {}
        (Setting::Off, Setting::Off) => missing.push("branch protection or ruleset"),
        (Setting::Unread(p), Setting::Unread(r)) => {
            unread.push(format!(
                "branch protection (status {p}) and rulesets (status {r}) not readable"
            ));
        }
        (Setting::Unread(status), Setting::Off) => {
            unread.push(format!("branch protection not readable (status {status})"));
        }
        (Setting::Off, Setting::Unread(status)) => {
            unread.push(format!("rulesets not readable (status {status})"));
        }
    }
}

/// Secret scanning, push protection, Dependabot alerts, branch protection or ruleset, SHA pinning and (public repos)
/// fork pull request approval on GitHub.
pub fn github_settings(
    repo: &Path,
    registry: Option<&Path>,
    remote: &dyn Remote,
) -> io::Result<Outcome> {
    let Some(slug) = slug_of(repo)? else {
        return Ok(Outcome::unknown("no GitHub origin url"));
    };
    let info = match repo_info(remote, &slug) {
        Ok(info) => info,
        Err(outcome) => return Ok(outcome),
    };
    let analysis = info.get("security_and_analysis").and_then(Value::as_object);
    let Some(analysis) = analysis.filter(|found| found.contains_key("secret_scanning")) else {
        // The API hides the settings: a private repo with an admin token is judged, else unknown.
        let admin = truthy(info.get("permissions").and_then(|perm| perm.get("admin")));
        return Ok(if truthy(info.get("private")) && admin {
            private_settings(&slug, remote)
        } else {
            Outcome::unknown(
                "security settings not visible (no admin token, or a private repo on a free plan)",
            )
        });
    };
    let mut missing: Vec<&str> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    for (key, label) in [
        ("secret_scanning", "secret scanning"),
        ("secret_scanning_push_protection", "push protection"),
    ] {
        let status = analysis
            .get(key)
            .and_then(|found| found.get("status"))
            .and_then(Value::as_str);
        if status != Some("enabled") {
            missing.push(label);
        }
    }
    match remote
        .gh_get(&format!("repos/{slug}/vulnerability-alerts"))
        .0
    {
        204 => {}
        404 => {
            // A lab keeps old pins: its alerts are off on purpose.
            if !is_lab(registry, Some(&slug))? {
                missing.push("Dependabot alerts");
            }
        }
        other => {
            unread.push(format!("Dependabot alerts not readable (status {other})"));
        }
    }
    let branch = info
        .get("default_branch")
        .and_then(Value::as_str)
        .unwrap_or("main");
    check_protection(&slug, branch, remote, &mut missing, &mut unread);
    let (perms_status, perms) = remote.gh_get(&format!("repos/{slug}/actions/permissions"));
    if let Some(perm) = perms
        .as_ref()
        .filter(|_| perms_status == HTTP_OK)
        .and_then(Value::as_object)
    {
        if truthy(perm.get("enabled")) {
            if !truthy(perm.get("sha_pinning_required")) {
                missing.push("SHA pinning for Actions");
            }
            if !truthy(info.get("private")) {
                match fork_approval(&slug, remote) {
                    Ok(true) => {}
                    Ok(false) => missing.push("fork approval for all external contributors"),
                    Err(status) => {
                        unread.push(format!("fork approval not readable (status {status})"));
                    }
                }
            }
        }
    } else {
        unread.push(format!(
            "Actions permissions not readable (status {perms_status})"
        ));
    }
    Ok(match (missing.is_empty(), unread.is_empty()) {
        (true, true) => Outcome::ok(format!("{slug}: all settings on")),
        (true, false) => Outcome::unknown(unread.join("; ")),
        (false, true) => Outcome::fail(format!("off: {}", missing.join(", "))),
        (false, false) => Outcome::fail(format!(
            "off: {}; {}",
            missing.join(", "),
            unread.join("; ")
        )),
    })
}

/// `old-runs` reads at most this many pages of 100 runs; a longer history is `unknown`.
const MAX_RUN_PAGES: u32 = 10;

/// Whether a job of the API ran on a runner that is not GitHub's. A job that no runner took has an empty group.
fn on_own_runner(job: &Value) -> bool {
    let group = job.get("runner_group_name").and_then(Value::as_str);
    group.is_some_and(|group| !group.is_empty() && group != "GitHub Actions")
        || job
            .get("labels")
            .and_then(Value::as_array)
            .is_some_and(|labels| labels.iter().any(|label| label == "self-hosted"))
}

/// One page of a list under `key` and the list's `total_count`, or the status when that cannot be read.
fn counted(remote: &dyn Remote, path: &str, key: &str) -> Result<(Vec<Value>, u64), u16> {
    let (status, body) = remote.gh_get(path);
    body.filter(|_| status == HTTP_OK)
        .and_then(|body| {
            let items = body.get(key)?.as_array()?.clone();
            Some((items, body.get("total_count")?.as_u64()?))
        })
        .ok_or(status)
}

/// Old Actions runs become readable with the repo, and a job on a self-hosted runner shows the runner's name.
///
/// A private repo fails when any attempt of any run had such a job; the detail names run ids, never a runner.
pub fn old_runs(repo: &Path, remote: &dyn Remote) -> io::Result<Outcome> {
    let Some(slug) = slug_of(repo)? else {
        return Ok(Outcome::unknown("no GitHub origin url"));
    };
    let info = match repo_info(remote, &slug) {
        Ok(info) => info,
        Err(outcome) => return Ok(outcome),
    };
    match info.get("private").and_then(Value::as_bool) {
        Some(true) => {}
        Some(false) => return Ok(Outcome::ok("already public: its runs are readable now")),
        None => return Ok(Outcome::unknown("private or public is not known")),
    }
    let mut ids: Vec<u64> = Vec::new();
    let mut total = 0;
    for page in 1..=MAX_RUN_PAGES {
        let path = format!("repos/{slug}/actions/runs?per_page=100&page={page}");
        let (runs, count) = match counted(remote, &path, "workflow_runs") {
            Ok(found) => found,
            Err(status) => {
                return Ok(Outcome::unknown(format!(
                    "runs not readable (status {status})"
                )));
            }
        };
        total = count;
        let last = runs.len() < 100;
        ids.extend(
            runs.iter()
                .filter_map(|run| run.get("id").and_then(Value::as_u64)),
        );
        if last || ids.len() as u64 >= total {
            break;
        }
    }
    let mut own: Vec<String> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    for id in &ids {
        // `filter=all`: the jobs of earlier attempts stay readable too.
        let path = format!("repos/{slug}/actions/runs/{id}/jobs?filter=all&per_page=100");
        match counted(remote, &path, "jobs") {
            Ok((jobs, _)) if jobs.iter().any(on_own_runner) => own.push(id.to_string()),
            Ok((jobs, count)) if jobs.len() as u64 >= count => {}
            _ => unread.push(id.to_string()),
        }
    }
    if !own.is_empty() {
        return Ok(Outcome::fail(format!(
            "{} run(s) used a self-hosted runner, delete them before the switch: {}",
            own.len(),
            shown(&own)
        )));
    }
    Ok(if (ids.len() as u64) < total {
        Outcome::unknown(format!("only {} of {total} runs were read", ids.len()))
    } else if unread.is_empty() {
        Outcome::ok(format!("{total} run(s), none on a self-hosted runner"))
    } else {
        Outcome::unknown(format!(
            "jobs of {} run(s) not read: {}",
            unread.len(),
            shown(&unread)
        ))
    })
}

/// The tracked workflow (or workflow draft) that deploys the Pages site, or `None`.
fn pages_workflow(repo: &Path) -> io::Result<Option<String>> {
    let flow = pattern(r"^\.github/(?:workflows|workflow-drafts)/[^/]+\.ya?ml$")?;
    Ok(tracked_text(repo)?
        .into_iter()
        .find(|file| flow.is_match(&file.name) && file.text.contains("actions/deploy-pages@"))
        .map(|file| file.name))
}

/// Check that the repo's docs site answers at `https://docs.evocaslab.com/<repo>/` (rule 12).
///
/// `unknown` while the org site itself does not answer (no repo could pass). A private repo on the free plan cannot
/// serve Pages, so before the switch the check reads what the repo can hold: a Pages deploy workflow (in
/// `.github/workflows/` or `.github/workflow-drafts/`) is `ok`, none is `fail`. A public repo whose page does not
/// answer yet is `unknown` (the first deploy may still be running), and so is a repo whose metadata cannot be read.
pub fn docs_site(repo: &Path, remote: &dyn Remote) -> io::Result<Outcome> {
    let slug = slug_of(repo)?;
    let name = match &slug {
        Some(slug) => slug
            .split_once('/')
            .map_or(slug.as_str(), |(_, name)| name)
            .to_owned(),
        None => repo
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned()),
    };
    let url = format!("{DOCS_ROOT}/{name}/");
    let status = remote.http_status(&url);
    if status == HTTP_OK {
        return Ok(Outcome::ok(url));
    }
    let answer = if status == 0 {
        "no answer".to_owned()
    } else {
        format!("status {status}")
    };
    if remote.http_status(&format!("{DOCS_ROOT}/")) != HTTP_OK {
        return Ok(Outcome::unknown(format!(
            "{url}: {answer} (the org site and DNS are not up)"
        )));
    }
    // An unread repo is not a public one: "no site yet" would send the reader after a deploy that cannot run.
    let private = match &slug {
        Some(slug) => match repo_info(remote, slug) {
            Ok(info) => truthy(info.get("private")),
            Err(unread) => {
                return Ok(Outcome::unknown(format!(
                    "{url}: {answer}; {}, so private or public is not known",
                    unread.detail
                )));
            }
        },
        None => false,
    };
    if private {
        return Ok(match pages_workflow(repo)? {
            None => Outcome::fail(
                "private: no Pages deploy workflow (.github/workflows/ or .github/workflow-drafts/)",
            ),
            Some(flow) => Outcome::ok(format!(
                "private: {flow} deploys {url} after the switch (Pages needs a public repo)"
            )),
        });
    }
    Ok(Outcome::unknown(format!("{url}: {answer} (no site yet)")))
}
