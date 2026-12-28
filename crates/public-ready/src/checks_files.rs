//! The ported checks that read tracked files, manifests and two external tools (batch A): `history-secrets`,
//! `names`, `package-names`, `agents-disclosure`, `brand-kit`, `architecture-docs`, `dossier`, `readme-current`,
//! `workflows`, `agent-entry`, `backlog-files`, `agent-integration` and `ai-disclosure`.
//!
//! Same contract as [`crate::checks`]: each takes the clone's folder, reads it without writing and returns an
//! [`Outcome`]; an `Err` is reported as `unknown` by [`crate::run_checks`]. A missing external tool (`gitleaks`,
//! `dossier`) is `unknown`, never a pass.
//!
//! The `names` check is a port of the `naming-prefixed-names` conformance check,
//! done natively so this tool needs no other checkout. Crate API facts: `toml` 1.x parses a document with
//! `text.parse::<toml::Table>()`; `regex` has no look-around, so the `npx` rule of `agent-integration` tests the
//! token after `npx` in code.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use regex::Regex;
use serde_json::Value;

use crate::Outcome;
use crate::git::{TrackedFile, base_name, git, lines_matching, pattern, slug_of, tracked_text};
use crate::scan::{as_stdin, is_shallow, tracked_read};

/// How many `path:line` hits a detail names before it says `(+N more)`.
const MAX_SHOWN: usize = 5;

/// The folder of the backlog item files.
const BACKLOG_DIR: &str = "docs/backlog";

const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
const README_NAMES: [&str; 4] = ["README.md", "README", "README.rst", "README.txt"];
/// The repo's recorded exceptions to `package-names` (product names).
const ALLOWED_NAMES_FILE: &str = "allowed-names.toml";
const PACKAGE_MANIFESTS: [&str; 3] = ["pyproject.toml", "Cargo.toml", "package.json"];
/// A manifest under one of these folders is test input or a sample, never published: `package-names` skips it.
const FIXTURE_DIRS: [&str; 5] = ["fixtures", "__fixtures__", "testdata", "tests", "samples"];
/// Folders the `names` walk does not enter (build, dependency and dot folders).
const SKIP_DIRS: [&str; 6] = ["node_modules", ".git", "target", ".venv", "dist", "build"];

/// The first few hits and the count.
fn shown(hits: &[String]) -> String {
    let extra = if hits.len() > MAX_SHOWN {
        format!(" (+{} more)", hits.len() - MAX_SHOWN)
    } else {
        String::new()
    };
    let first: Vec<&str> = hits.iter().take(MAX_SHOWN).map(String::as_str).collect();
    format!("{}{extra}", first.join(", "))
}

/// Problems joined as one fail line, or `ok` with the detail the caller built.
fn fail_or_ok(problems: &[String], ok: impl FnOnce() -> String) -> Outcome {
    if problems.is_empty() {
        Outcome::ok(ok())
    } else {
        Outcome::fail(problems.join("; "))
    }
}

/// Run `program` in `repo` with the hook variables removed (a hook exports its own repository).
fn run_tool(program: &Path, args: &[&str], repo: &Path) -> io::Result<Output> {
    let mut command = Command::new(program);
    command.args(args).current_dir(repo);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command.output()
}

/// Every tracked path, in `git ls-files` order.
fn tracked_names(repo: &Path) -> io::Result<Vec<String>> {
    Ok(git(repo, &["ls-files", "-z"])?
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// A file's text with invalid UTF-8 replaced, like Python's `errors="replace"`.
fn read_lossy(path: &Path) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

/// The last path component of a repo-relative name.
fn file_name(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// `history-secrets`: gitleaks over the whole history of the clone.
pub fn history_secrets(repo: &Path) -> io::Result<Outcome> {
    history_secrets_with(repo, Path::new("gitleaks"))
}

/// [`history_secrets`] with the gitleaks program named (a test passes a fake).
pub fn history_secrets_with(repo: &Path, program: &Path) -> io::Result<Outcome> {
    let target = repo.to_string_lossy();
    let args = [
        "git",
        "--redact",
        "--no-banner",
        "--exit-code",
        "1",
        target.as_ref(),
    ];
    let done = match run_tool(program, &args, repo) {
        Ok(done) => done,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Outcome::unknown("gitleaks is not installed"));
        }
        Err(error) => return Err(error),
    };
    let secret = || {
        Outcome::fail(
            "gitleaks found a secret in the history: run `gitleaks git --redact -v` in the clone",
        )
    };
    let broken = |code: Option<i32>| {
        Outcome::unknown(code.map_or_else(
            || "gitleaks was stopped by a signal".to_owned(),
            |code| format!("gitleaks exited {code}"),
        ))
    };
    match done.status.code() {
        Some(0) => {}
        Some(1) => return Ok(secret()),
        code => return Ok(broken(code)),
    }
    // `gitleaks git` reads the patches only.
    let mut messages = git(repo, &["log", "--all", "--format=%B"])?;
    messages.push_str(&git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)%0a%(contents)",
            "refs/tags",
        ],
    )?);
    let mut command = Command::new(program);
    command
        .args(["stdin", "--redact", "--no-banner", "--exit-code", "1"])
        .current_dir(repo)
        .stdin(as_stdin(&messages)?);
    match command.output()?.status.code() {
        Some(0) => {}
        Some(1) => {
            return Ok(Outcome::fail(
                "gitleaks found a secret in a commit or tag message",
            ));
        }
        code => return Ok(broken(code)),
    }
    Ok(if is_shallow(repo)? {
        Outcome::unknown("nothing found, but shallow clone: the older history is not here")
    } else {
        Outcome::ok("no finding in the history's patches, commit and tag messages")
    })
}

/// A string-valued key of a TOML table.
fn toml_str<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
    table.get(key).and_then(toml::Value::as_str)
}

/// A TOML sub-table.
fn toml_table<'a>(table: &'a toml::Table, key: &str) -> Option<&'a toml::Table> {
    table.get(key).and_then(toml::Value::as_table)
}

/// A TOML file as a table, empty when it is unreadable or invalid.
fn read_toml(path: &Path) -> toml::Table {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .unwrap_or_default()
}

/// The repo's `owner/repo` (lower case): the origin url, else the two last folders of the path.
fn repo_slug(repo: &Path) -> io::Result<String> {
    if let Some(slug) = slug_of(repo)? {
        return Ok(slug.to_lowercase());
    }
    let parent = repo.parent().map_or_else(String::new, base_name);
    Ok(format!("{parent}/{}", base_name(repo)).to_lowercase())
}

/// Whether a package name starts with the owner or the repo name plus a dash or underscore.
fn prefixed(name: &str, slug: &str) -> bool {
    let low = name.to_lowercase();
    let (owner, repo_name) = slug.split_once('/').unwrap_or((slug, ""));
    let starts_with = |prefix: &str| {
        low.starts_with(&format!("{prefix}-")) || low.starts_with(&format!("{prefix}_"))
    };
    starts_with(owner) || starts_with(repo_name)
}

/// Whether a package name starts with the owner plus a dash or underscore.
fn owner_prefixed(name: &str, slug: &str) -> bool {
    let low = name.to_lowercase();
    let owner = slug.split_once('/').map_or(slug, |(owner, _)| owner);
    low.starts_with(&format!("{owner}-")) || low.starts_with(&format!("{owner}_"))
}

/// Files called `wanted` anywhere in `repo` outside build, dependency and dot folders, in sorted order
/// (a stack, like the original script).
fn walk(repo: &Path, wanted: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut stack = vec![repo.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let mut entries = fs::read_dir(&folder)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                let linked = fs::symlink_metadata(&path)?.file_type().is_symlink();
                if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') && !linked {
                    stack.push(path);
                }
            } else if name == wanted {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// Whether a manifest sits under the repo's `variants` folder (overlay templates a template repo copies in).
fn in_variants(repo: &Path, manifest: &Path) -> bool {
    manifest.starts_with(repo.join("variants"))
}

/// Whether any Cargo package of the repo has a binary target (an app or tool repo, not a library).
fn has_bin_crate(manifests: &[PathBuf]) -> bool {
    manifests.iter().any(|manifest| {
        let folder = manifest.parent().unwrap_or(manifest);
        folder.join("src").join("main.rs").is_file() || folder.join("src").join("bin").is_dir()
    })
}

/// A path relative to the repo with `/` separators.
fn relative(repo: &Path, path: &Path) -> String {
    path.strip_prefix(repo)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// (has a package, problems) for one `Cargo.toml`: a lib has a prefixed name, libs and bins are named explicitly.
fn cargo_naming_problems(
    repo: &Path,
    manifest: &Path,
    slug: &str,
    inherited: Option<&toml::Value>,
) -> (bool, Vec<String>) {
    let data = read_toml(manifest);
    let Some(package) = toml_table(&data, "package") else {
        return (false, Vec::new());
    };
    let name = toml_str(package, "name").unwrap_or_default();
    let folder = manifest.parent().unwrap_or(manifest);
    let place = relative(repo, manifest);
    let mut problems = Vec::new();
    let lib = toml_table(&data, "lib");
    // A `publish = false` internal library keeps its name (practices/public-repo-standard.md), as `package-names` does.
    let internal = unpublished(package.get("publish"), inherited);
    if !internal && (folder.join("src").join("lib.rs").is_file() || lib.is_some()) {
        if !prefixed(name, slug) {
            problems.push(format!("{place}: library `{name}` has no umbrella prefix"));
        } else if owner_prefixed(name, slug)
            && lib.is_none_or(|lib| toml_str(lib, "name").is_none_or(str::is_empty))
        {
            problems.push(format!("{place}: `{name}` has no explicit [lib] name"));
        }
    }
    let has_bins = data
        .get("bin")
        .and_then(toml::Value::as_array)
        .is_some_and(|bins| !bins.is_empty());
    let has_target =
        folder.join("src").join("main.rs").is_file() || folder.join("src").join("bin").is_dir();
    if has_target && !has_bins {
        problems.push(format!("{place}: no explicit [[bin]] name"));
    }
    (true, problems)
}

/// Whether a `Cargo.toml` can be read and parsed.
fn parses_toml(manifest: &Path) -> bool {
    fs::read_to_string(manifest).is_ok_and(|text| text.parse::<toml::Table>().is_ok())
}

/// Whether a `package.json` can be read and holds a JSON object.
fn parses_json_object(manifest: &Path) -> bool {
    fs::read_to_string(manifest)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|info| info.is_object())
}

/// (has a public package, problems) for one `package.json`: a scoped or prefixed name, `bin` as a mapping.
fn npm_naming_problems(repo: &Path, manifest: &Path, slug: &str) -> (bool, Vec<String>) {
    let Some(Value::Object(info)) = fs::read_to_string(manifest)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return (false, Vec::new());
    };
    if info.get("private") == Some(&Value::Bool(true)) {
        return (false, Vec::new());
    }
    let name = info.get("name").and_then(Value::as_str).unwrap_or_default();
    if name.is_empty() {
        return (false, Vec::new());
    }
    let place = relative(repo, manifest);
    let mut problems = Vec::new();
    if !name.starts_with('@') && !prefixed(name, slug) {
        problems.push(format!("{place}: `{name}` is neither scoped nor prefixed"));
    }
    if info.get("bin").is_some_and(Value::is_string) {
        problems.push(format!(
            "{place}: `bin` is a string (the command name is inferred)"
        ));
    }
    (true, problems)
}

/// `names`: prefixed library names, explicit `[lib]` and `[[bin]]` names and an npm `bin` mapping.
///
/// `ok` (not applicable) with no Cargo or npm package to publish; `unknown` when there is none and a manifest cannot
/// be read. The one-slug-file rule has no detector yet.
pub fn names(repo: &Path) -> io::Result<Outcome> {
    let slug = repo_slug(repo)?;
    let cargo = walk(repo, "Cargo.toml")?;
    let library_repo = !has_bin_crate(&cargo);
    let mut found = false;
    let mut problems: Vec<String> = Vec::new();
    let inherited = toml_table(&read_toml(&repo.join("Cargo.toml")), "workspace")
        .and_then(|workspace| toml_table(workspace, "package"))
        .and_then(|package| package.get("publish"))
        .cloned();
    for manifest in cargo.iter().filter(|path| !in_variants(repo, path)) {
        let (has, found_problems) =
            cargo_naming_problems(repo, manifest, &slug, inherited.as_ref());
        found = found || has;
        problems.extend(found_problems.into_iter().filter(|problem| {
            library_repo || !(problem.contains("library") || problem.contains("[lib]"))
        }));
    }
    let npm: Vec<PathBuf> = walk(repo, "package.json")?
        .into_iter()
        .filter(|path| !in_variants(repo, path))
        .collect();
    for manifest in &npm {
        let (has, found_problems) = npm_naming_problems(repo, manifest, &slug);
        found = found || has;
        problems.extend(found_problems);
    }
    if !found {
        let unread: Vec<String> = cargo
            .iter()
            .filter(|path| !in_variants(repo, path) && !parses_toml(path))
            .chain(npm.iter().filter(|path| !parses_json_object(path)))
            .map(|path| relative(repo, path))
            .collect();
        return Ok(if unread.is_empty() {
            Outcome::ok("naming-prefixed-names: n.a. (no Cargo or npm package to publish)")
        } else {
            Outcome::unknown(format!(
                "naming-prefixed-names: cannot read {}",
                shown(&unread)
            ))
        });
    }
    if problems.is_empty() {
        return Ok(Outcome::ok(
            "naming-prefixed-names ok (the one-slug-file rule has no detector yet)",
        ));
    }
    let more = if problems.len() > 3 {
        format!(" (+{} more)", problems.len() - 3)
    } else {
        String::new()
    };
    let first: Vec<&str> = problems.iter().take(3).map(String::as_str).collect();
    Ok(Outcome::fail(format!("{}{more}", first.join("; "))))
}

/// Whether a Cargo `publish` value keeps the crate off crates.io: `false` or `[]`, or `publish.workspace = true`
/// over a workspace `publish` that is.
fn unpublished(publish: Option<&toml::Value>, workspace_publish: Option<&toml::Value>) -> bool {
    let inherits = publish
        .and_then(toml::Value::as_table)
        .and_then(|table| table.get("workspace"))
        == Some(&toml::Value::Boolean(true));
    let value = if inherits { workspace_publish } else { publish };
    match value {
        Some(toml::Value::Boolean(false)) => true,
        Some(toml::Value::Array(list)) => list.is_empty(),
        _ => false,
    }
}

/// `[workspace.package] publish` of the repo's root `Cargo.toml`, when it sets one.
fn workspace_publish(manifests: &[TrackedFile]) -> Option<toml::Value> {
    let root = manifests.iter().find(|file| file.name == "Cargo.toml")?;
    let table = root.text.parse::<toml::Table>().ok()?;
    toml_table(toml_table(&table, "workspace")?, "package")?
        .get("publish")
        .cloned()
}

/// (registry name, private) of one manifest; the name is `None` when it declares none (a workspace root).
fn manifest_name(
    base: &str,
    text: &str,
    inherited: Option<&toml::Value>,
) -> (Option<String>, bool) {
    if base == "package.json" {
        let Ok(Value::Object(data)) = serde_json::from_str::<Value>(text) else {
            return (None, false);
        };
        let name = data.get("name").and_then(Value::as_str).map(str::to_owned);
        return (name, data.get("private") == Some(&Value::Bool(true)));
    }
    let Ok(data) = text.parse::<toml::Table>() else {
        return (None, false);
    };
    if base == "Cargo.toml" {
        let package = toml_table(&data, "package");
        let name = package
            .and_then(|table| toml_str(table, "name"))
            .map(str::to_owned);
        let private = unpublished(package.and_then(|table| table.get("publish")), inherited);
        return (name, private);
    }
    let project = toml_table(&data, "project");
    let name = project
        .and_then(|table| toml_str(table, "name"))
        .map(str::to_owned);
    let private = project
        .and_then(|table| table.get("classifiers"))
        .and_then(toml::Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|item| item.as_str() == Some("Private :: Do Not Upload"))
        });
    (name, private)
}

/// The names a repo's own `allowed-names.toml` exempts from `package-names`: a product name kept on purpose.
///
/// The file is tracked, so the exception is reviewed and recorded; every entry needs a reason, an entry without one
/// allows nothing. Format: `[[allowed]]` tables with `name` and `reason`.
fn allowed_package_names(files: &[TrackedFile]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let Some(file) = files.iter().find(|file| file.name == ALLOWED_NAMES_FILE) else {
        return names;
    };
    let Ok(table) = file.text.parse::<toml::Table>() else {
        return names;
    };
    let entries = table
        .get("allowed")
        .and_then(toml::Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for entry in entries {
        let name = entry.get("name").and_then(toml::Value::as_str);
        let reason = entry.get("reason").and_then(toml::Value::as_str);
        if let (Some(name), Some(reason)) = (name, reason)
            && !reason.trim().is_empty()
        {
            names.insert(name.to_lowercase().replace('_', "-"));
        }
    }
    names
}

/// `package-names`: `evocaslab-*` (Cargo, `PyPI`) or `@evocaslab/*` (npm) on every published manifest, except the
/// names in the repo's `allowed-names.toml`.
pub fn package_names(repo: &Path) -> io::Result<Outcome> {
    let all = tracked_text(repo)?;
    let allowed = allowed_package_names(&all);
    let manifests: Vec<TrackedFile> = all
        .into_iter()
        .filter(|file| {
            let mut parts: Vec<&str> = file.name.split('/').collect();
            let base = parts.pop().unwrap_or_default();
            PACKAGE_MANIFESTS.contains(&base)
                && !parts.iter().any(|part| FIXTURE_DIRS.contains(part))
        })
        .collect();
    if manifests.is_empty() {
        return Ok(Outcome::unknown(
            "no Cargo.toml, pyproject.toml or package.json",
        ));
    }
    let inherited = workspace_publish(&manifests);
    let mut bad = Vec::new();
    let mut broken = Vec::new();
    let mut checked: usize = 0;
    let mut excepted: usize = 0;
    for file in &manifests {
        let base = file_name(&file.name);
        if !parses(base, &file.text) {
            broken.push(file.name.clone());
            continue;
        }
        let (found, private) = manifest_name(base, &file.text, inherited.as_ref());
        let Some(found) = found.filter(|_| !private) else {
            continue;
        };
        checked += 1;
        let name = if base == "pyproject.toml" {
            found.to_lowercase().replace('_', "-")
        } else {
            found.clone()
        };
        let wanted = if base == "package.json" {
            "@evocaslab/"
        } else {
            "evocaslab-"
        };
        if name.starts_with(wanted) {
            continue;
        }
        if allowed.contains(&name.to_lowercase()) {
            excepted += 1;
        } else {
            bad.push(format!("{} name `{found}` is not {wanted}*", file.name));
        }
    }
    Ok(if !bad.is_empty() {
        Outcome::fail(shown(&bad))
    } else if !broken.is_empty() {
        Outcome::unknown(format!("manifest(s) that do not parse: {}", shown(&broken)))
    } else {
        Outcome::ok(format!(
            "{} published manifest(s) prefixed, {excepted} not prefixed but allowed by {ALLOWED_NAMES_FILE}, {} private or unnamed",
            checked - excepted,
            manifests.len() - checked
        ))
    })
}

/// Whether a manifest is valid JSON or TOML.
fn parses(base: &str, text: &str) -> bool {
    if base == "package.json" {
        serde_json::from_str::<Value>(text).is_ok()
    } else {
        text.parse::<toml::Table>().is_ok()
    }
}

/// `agents-disclosure`: no host, tailnet name, private address or credential location in the instruction files.
pub fn agents_disclosure(repo: &Path) -> io::Result<Outcome> {
    // `[/]` keeps this source line from matching its own pattern.
    let rules: [(&str, &str); 6] = [
        ("tailnet name", r"(?i)\.ts\.net\b|\btailnet\b|\btailscale\b"),
        (
            "tailscale address",
            r"\b100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}\b",
        ),
        (
            "private address",
            r"\b(?:192\.168|10\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b",
        ),
        (
            "credential location",
            r"(?i)~/\.(?:ssh|aws|gnupg|config/gh)\b|/etc/\S*(?:secret|credential)",
        ),
        (
            "internal host",
            r"\bssh\s+\w+@[\w.-]+|\b[\w-]+\.(?:lan|internal|local)\b",
        ),
        ("private folder", r"registry[/]private"),
    ];
    let instructions = |name: &str| INSTRUCTION_FILES.contains(&file_name(name));
    let (files, mut unread) = tracked_read(repo)?;
    let files: Vec<TrackedFile> = files
        .into_iter()
        .filter(|file| instructions(&file.name))
        .collect();
    unread.retain(|name| instructions(name));
    let mut hits: BTreeSet<String> = BTreeSet::new();
    for (label, source) in rules {
        for place in lines_matching(&files, &pattern(source)?) {
            hits.insert(format!("{place} ({label})"));
        }
    }
    if !hits.is_empty() {
        let list: Vec<String> = hits.into_iter().collect();
        Ok(Outcome::fail(shown(&list)))
    } else if !unread.is_empty() {
        Ok(Outcome::unknown(format!(
            "instruction file(s) not read (over 10 MB, missing or unreadable): {}",
            shown(&unread)
        )))
    } else {
        Ok(Outcome::ok(format!(
            "{} instruction file(s) clean",
            files.len()
        )))
    }
}

/// Whether `text` matches `glob`, where `*` matches any run of characters (also `/`) like Python's `fnmatch`.
fn glob_match(glob: &str, text: &str) -> bool {
    let glob: Vec<char> = glob.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut at = vec![vec![false; text.len() + 1]; glob.len() + 1];
    at[0][0] = true;
    for (i, wanted) in glob.iter().enumerate() {
        for j in 0..=text.len() {
            if !at[i][j] {
                continue;
            }
            if *wanted == '*' {
                at[i + 1][j..].fill(true);
            } else if text.get(j) == Some(wanted) {
                at[i + 1][j + 1] = true;
            }
        }
    }
    at[glob.len()][text.len()]
}

/// The first tracked path matching a glob in `globs` (case-insensitive), globs in order.
fn exists_any(repo: &Path, globs: &[&str]) -> io::Result<Option<String>> {
    let tracked = tracked_names(repo)?;
    Ok(globs.iter().find_map(|glob| {
        tracked
            .iter()
            .find(|name| glob_match(glob, &name.to_lowercase()))
            .cloned()
    }))
}

/// `brand-kit`: a tracked `brand.yaml` and a brand book.
pub fn brand_kit(repo: &Path) -> io::Result<Outcome> {
    let source = exists_any(repo, &["brand.yaml", "brand/brand.yaml", "**/brand.yaml"])?;
    let book = exists_any(
        repo,
        &[
            "brand.md",
            "brand/*.md",
            "docs/brand*.md",
            "docs/brand/*.md",
            "docs/design/brand*.md",
        ],
    )?;
    let mut problems = Vec::new();
    if source.is_none() {
        problems.push("no brand.yaml".to_owned());
    }
    if book.is_none() {
        problems.push("no brand book (BRAND.md or docs/brand*)".to_owned());
    }
    Ok(fail_or_ok(&problems, || {
        format!(
            "{} and {}",
            source.unwrap_or_default(),
            book.unwrap_or_default()
        )
    }))
}

/// `architecture-docs`: an architecture page and a user stories or use cases page.
pub fn architecture_docs(repo: &Path) -> io::Result<Outcome> {
    let arch = exists_any(
        repo,
        &[
            "architecture.md",
            "docs/architecture*",
            "docs/architecture/*",
        ],
    )?;
    let stories = exists_any(
        repo,
        &[
            "docs/user-stories*",
            "docs/use-cases*",
            "docs/stories*",
            "docs/design/user-stories*",
            "user-stories*",
        ],
    )?;
    let mut problems = Vec::new();
    if arch.is_none() {
        problems.push("no ARCHITECTURE.md or docs/architecture".to_owned());
    }
    if stories.is_none() {
        problems.push("no user stories or use cases page".to_owned());
    }
    Ok(fail_or_ok(&problems, || {
        format!(
            "{} and {}",
            arch.unwrap_or_default(),
            stories.unwrap_or_default()
        )
    }))
}

/// `workflows`: a check workflow (push or pull request) and a release workflow (tag or release trigger).
pub fn workflows(repo: &Path) -> io::Result<Outcome> {
    let workflow = pattern(r"^\.github/workflows/.*\.ya?ml$")?;
    let trigger =
        pattern(r"(?m)^\s*(?:push|pull_request)\s*:|\bon:\s*\[?[^\n]*(?:push|pull_request)")?;
    let release = pattern(r"tags\s*:|release\s*:|types:\s*\[?\s*(?:published|released)")?;
    let flows: Vec<TrackedFile> = tracked_text(repo)?
        .into_iter()
        .filter(|file| workflow.is_match(&file.name))
        .collect();
    let first = |wanted: &Regex| {
        flows
            .iter()
            .find(|file| wanted.is_match(&file.text))
            .map(|file| file.name.clone())
    };
    let check = first(&trigger);
    let release = first(&release);
    let mut problems = Vec::new();
    if check.is_none() {
        problems.push("no check workflow (push or pull_request)".to_owned());
    }
    if release.is_none() {
        problems.push("no release workflow (tag or release trigger)".to_owned());
    }
    Ok(fail_or_ok(&problems, || {
        format!(
            "check: {}; release: {}",
            check.unwrap_or_default(),
            release.unwrap_or_default()
        )
    }))
}

/// `agent-entry`: `AGENTS.md` exists; `CLAUDE.md`, when present, holds only `@AGENTS.md`.
pub fn agent_entry(repo: &Path) -> io::Result<Outcome> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    for entry in fs::read_dir(repo)? {
        names.insert(entry?.file_name().to_string_lossy().into_owned());
    }
    if !names.contains("AGENTS.md") {
        return Ok(Outcome::fail(
            "no AGENTS.md (the file every provider reads)",
        ));
    }
    let has_claude = names.contains("CLAUDE.md");
    if has_claude {
        let text = fs::read_to_string(repo.join("CLAUDE.md"))?;
        let content: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        if content != ["@AGENTS.md"] {
            return Ok(Outcome::fail(
                "CLAUDE.md holds more than the line `@AGENTS.md`",
            ));
        }
    }
    Ok(Outcome::ok(if has_claude {
        "AGENTS.md and CLAUDE.md as an import"
    } else {
        "AGENTS.md"
    }))
}

/// `backlog-files`: no tracked `B-*.md` item file in the backlog folder.
///
/// It asks git which files are tracked: a file left in the tree is published whatever the backlog adapter says.
pub fn backlog_files(repo: &Path) -> io::Result<Outcome> {
    let item = pattern(&format!("^{}/B-[^/]+\\.md$", regex::escape(BACKLOG_DIR)))?;
    let listing = git(repo, &["ls-files", "-z", "--", BACKLOG_DIR])?;
    let mut items: Vec<String> = listing
        .split('\0')
        .filter(|name| item.is_match(name))
        .map(str::to_owned)
        .collect();
    items.sort();
    if items.is_empty() {
        Ok(Outcome::ok("no backlog item files"))
    } else {
        Ok(Outcome::fail(format!(
            "{} item file(s), export them to the backlog first: {}",
            items.len(),
            shown(&items)
        )))
    }
}

/// Whether a skill text fetches or runs unpinned code: `curl`, `wget`, or `npx` of anything but `skills`.
fn fetches_code(text: &str, plain: &Regex, npx: &Regex) -> bool {
    plain.is_match(text)
        || npx.captures_iter(text).any(|caps| {
            let token = caps.get(1).map_or("", |found| found.as_str());
            let safe = token.strip_prefix("skills").is_some_and(|rest| {
                !rest
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            });
            !safe
        })
}

/// `agent-integration`: `skills/<repo>/SKILL.md` (name = folder, no `scripts/`, no fetch) and a README "Use with AI".
pub fn agent_integration(repo: &Path) -> io::Result<Outcome> {
    let tracked = tracked_names(repo)?;
    let skill_path = pattern(r"^skills/[^/]+/SKILL\.md$")?;
    let front = pattern(r"(?s)^---\n(.*?)\n---")?;
    let name_line = pattern(r"(?m)^name:\s*(\S+)\s*$")?;
    let plain = pattern(r"\b(?:curl|wget)\b")?;
    let npx = pattern(r"npx\s+(\S+)")?;
    let skills: Vec<&String> = tracked.iter().filter(|n| skill_path.is_match(n)).collect();
    let mut problems: Vec<String> = Vec::new();
    if skills.is_empty() {
        problems.push("no skills/<repo>/SKILL.md".to_owned());
    }
    for rel in &skills {
        let folder = rel.split('/').nth(1).unwrap_or_default();
        let text = read_lossy(&repo.join(rel))?;
        let named = front
            .captures(&text)
            .and_then(|caps| caps.get(1))
            .and_then(|head| name_line.captures(head.as_str()))
            .and_then(|caps| caps.get(1).map(|value| value.as_str().to_owned()));
        if named.is_none_or(|value| value.trim_matches(['"', '\'']) != folder) {
            problems.push(format!("{rel}: front matter `name` is not the folder name"));
        }
        let scripts = format!("skills/{folder}/scripts/");
        if tracked.iter().any(|n| n.starts_with(&scripts)) {
            problems.push(format!("{scripts} (a public skill ships no scripts)"));
        }
        if fetches_code(&text, &plain, &npx) {
            problems.push(format!("{rel}: fetches or runs unpinned code"));
        }
    }
    let manifest = |wanted: &str| -> io::Result<String> {
        if tracked.iter().any(|n| n == wanted) {
            read_lossy(&repo.join(wanted))
        } else {
            Ok(String::new())
        }
    };
    let pyproject = manifest("pyproject.toml")?;
    let cargo = manifest("Cargo.toml")?;
    let has_cli = pyproject.contains("[project.scripts]")
        || (cargo.contains("clap") && tracked.iter().any(|n| n.ends_with("src/main.rs")));
    if has_cli && !skills.is_empty() {
        let mut skill_text = Vec::new();
        for rel in &skills {
            skill_text.push(read_lossy(&repo.join(rel))?);
        }
        let skill_text = skill_text.join("\n");
        let missing: Vec<&str> = ["--json", "agent-help", "schema_version"]
            .into_iter()
            .filter(|word| !skill_text.contains(word))
            .collect();
        if !missing.is_empty() {
            problems.push(format!(
                "CLI contract not in the skill: {}",
                missing.join(", ")
            ));
        }
    }
    let readme = tracked.iter().find(|n| README_NAMES.contains(&n.as_str()));
    let body = match readme {
        Some(name) => read_lossy(&repo.join(name))?,
        None => String::new(),
    };
    if !pattern(r"(?im)^#+\s*Use with AI")?.is_match(&body) {
        problems.push("README has no \"Use with AI agents\" section".to_owned());
    }
    Ok(fail_or_ok(&problems, || {
        format!(
            "{} and the README section",
            skills.first().map_or("", |name| name.as_str())
        )
    }))
}

/// `ai-disclosure`: a README "How this is built" section that says how AI was used (it names AI or an LLM).
pub fn ai_disclosure(repo: &Path) -> io::Result<Outcome> {
    let tracked = tracked_names(repo)?;
    let Some(name) = tracked.iter().find(|n| README_NAMES.contains(&n.as_str())) else {
        return Ok(Outcome::fail("no README"));
    };
    let body = read_lossy(&repo.join(name))?;
    let heading = pattern(r"(?i)^(#+)\s*How this is built\b")?;
    let next = pattern(r"^(#+)\s")?;
    let ai = pattern(r"\b(?:AI|LLMs?)\b")?;
    let depth = |found: &Regex, line: &str| Some(found.captures(line)?.get(1)?.len());
    let mut lines = body.lines();
    let Some(level) = lines.by_ref().find_map(|line| depth(&heading, line)) else {
        return Ok(Outcome::fail(format!(
            "{name} has no \"How this is built\" section"
        )));
    };
    // The section ends at the next heading of the same or a higher level.
    let mentioned = lines
        .take_while(|line| depth(&next, line).is_none_or(|found| found > level))
        .any(|line| ai.is_match(line));
    Ok(if mentioned {
        Outcome::ok(format!("{name} says how AI was used"))
    } else {
        Outcome::fail(format!(
            "{name}: \"How this is built\" does not say whether AI was used"
        ))
    })
}

/// The result rows of `dossier check [names] --json`; the inner `Err` is the `unknown` to report when dossier gave
/// none.
fn dossier_rows(
    repo: &Path,
    program: &Path,
    names: &[&str],
) -> io::Result<Result<Vec<Value>, Outcome>> {
    let target = repo.to_string_lossy();
    let mut args = vec!["check"];
    args.extend_from_slice(names);
    args.extend_from_slice(&["--json", "--root", target.as_ref()]);
    let done = match run_tool(program, &args, repo) {
        Ok(done) => done,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Err(Outcome::unknown(
                "no dossier binary (just setup-extras installs it)",
            )));
        }
        Err(error) => return Err(error),
    };
    let stdout = String::from_utf8_lossy(&done.stdout);
    let rows = serde_json::from_str::<Value>(&stdout)
        .ok()
        .and_then(|value| value.get("results").and_then(Value::as_array).cloned());
    Ok(rows.ok_or_else(|| {
        let stderr = String::from_utf8_lossy(&done.stderr);
        let last = stderr.trim().lines().last().unwrap_or("no output");
        Outcome::unknown(format!("dossier gave no result: {last}"))
    }))
}

/// `readme-current`: the generated README blocks match the repo, as `dossier check readme-current` says. A repo that
/// declares no blocks is `ok` (n.a.).
pub fn readme_current(repo: &Path) -> io::Result<Outcome> {
    readme_current_with(repo, Path::new("dossier"))
}

/// [`readme_current`] with the program named (a test passes a fake).
pub fn readme_current_with(repo: &Path, program: &Path) -> io::Result<Outcome> {
    const NEEDS: &str = "needs dossier 0.7.0 or later";
    let rows = match dossier_rows(repo, program, &["readme-current"])? {
        Ok(rows) => rows,
        Err(outcome) => {
            return Ok(Outcome::unknown(format!("{} ({NEEDS})", outcome.detail)));
        }
    };
    let row = rows
        .iter()
        .find(|row| row.get("check").and_then(Value::as_str) == Some("readme-current"));
    let Some(row) = row else {
        return Ok(Outcome::unknown(format!(
            "dossier gave no readme-current result ({NEEDS})"
        )));
    };
    let message = row.get("message").and_then(Value::as_str).unwrap_or("");
    Ok(match row.get("status").and_then(Value::as_str) {
        Some("ok") => Outcome::ok(message),
        Some("n-a") => Outcome::ok(format!("n.a.: {message}")),
        Some("fail") => Outcome::fail(message),
        Some("unknown") => Outcome::unknown(message),
        other => Outcome::unknown(format!(
            "unknown dossier status `{}`",
            other.unwrap_or("none")
        )),
    })
}

/// `dossier`: `dossier check --json`; a fail fails, an unknown is unknown, no binary is unknown.
pub fn dossier(repo: &Path) -> io::Result<Outcome> {
    dossier_with(repo, Path::new("dossier"))
}

/// [`dossier`] with the program named (a test passes a fake).
pub fn dossier_with(repo: &Path, program: &Path) -> io::Result<Outcome> {
    let rows = match dossier_rows(repo, program, &[])? {
        Ok(rows) => rows,
        Err(outcome) => return Ok(outcome),
    };
    let status = |row: &Value| row.get("status").and_then(Value::as_str).map(str::to_owned);
    let named = |wanted: &dyn Fn(Option<&str>) -> bool| -> Vec<String> {
        rows.iter()
            .filter(|row| wanted(status(row).as_deref()))
            .map(|row| {
                row.get("check")
                    .and_then(Value::as_str)
                    .unwrap_or("?")
                    .to_owned()
            })
            .collect()
    };
    let failed = named(&|status| status == Some("fail"));
    // A status this version does not know is never a pass.
    let unknown = named(&|status| !matches!(status, Some("ok" | "fail" | "n-a")));
    if !failed.is_empty() {
        return Ok(Outcome::fail(format!(
            "failed: {} (run `dossier check` in the repo for the messages)",
            failed.join(", ")
        )));
    }
    if !unknown.is_empty() {
        return Ok(Outcome::unknown(format!(
            "could not tell: {}",
            unknown.join(", ")
        )));
    }
    // `n-a` is dossier's "nothing to check": it does not fail, and it is not counted as ok.
    let passed = named(&|status| status == Some("ok")).len();
    let not_applicable = rows.len().saturating_sub(passed);
    Ok(match (passed, not_applicable) {
        (0, _) => Outcome::unknown("no dossier check ran"),
        (_, 0) => Outcome::ok(format!("{passed} dossier check(s) ok")),
        _ => Outcome::ok(format!(
            "{passed} dossier check(s) ok, {not_applicable} n-a"
        )),
    })
}
