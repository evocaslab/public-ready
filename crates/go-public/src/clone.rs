//! Is the clone exactly what would go public?

use std::path::Path;

use public_ready::git::{git_output, pattern};

use crate::github::one_line;

/// Run git in the clone; the output, or what it said when it failed.
pub fn git(clone: &Path, args: &[&str]) -> Result<String, String> {
    let name = args.first().copied().unwrap_or_default();
    let output = git_output(clone, args).map_err(|why| format!("git {name}: {why}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let said = one_line(&String::from_utf8_lossy(&output.stderr));
        Err(format!("git {name} failed: {said}"))
    }
}

/// Every ref of origin with its commit, read from origin itself. GitHub's own trial merges of pull requests change
/// without a push, so they are left out.
pub fn tips(clone: &Path) -> Result<String, String> {
    let all = git(clone, &["ls-remote", "origin"])?;
    let kept: Vec<_> = all
        .lines()
        .filter(|line| !(line.contains("\trefs/pull/") && line.ends_with("/merge")))
        .collect();
    Ok(kept.join("\n"))
}

/// Bring the clone up to date with origin and return origin's refs; an error means that no check can be trusted.
pub fn prepare(slug: &str, clone: &Path, extra: &[String]) -> Result<String, String> {
    if !clone.join(".git").exists() {
        return Err(format!("no clone at {}", clone.display()));
    }
    // the url as written, without the clone's `insteadOf` rewrites
    let url = git(clone, &["config", "--get", "remote.origin.url"])
        .map_err(|_| "the clone has no origin".to_owned())?;
    let of_github = pattern(
        r"^(?:https://(?:[^/@]+@)?|ssh://git@|git@)github\.com[:/]([^/]+/[^/]+?)(?:\.git)?/?$",
    )
    .map_err(|why| why.to_string())?;
    let found = of_github
        .captures(&url)
        .and_then(|caps| caps.get(1))
        .map_or("", |name| name.as_str());
    if !found.eq_ignore_ascii_case(slug) {
        return Err(format!(
            "the clone at {} is not of this repo",
            clone.display()
        ));
    }
    if git(clone, &["rev-parse", "--is-shallow-repository"])? != "false" {
        return Err("the clone is shallow: a part of the history is missing".to_owned());
    }
    // before the fetch, so a push in between is seen as a change
    let before = tips(clone)?;
    git(clone, &["fetch", "-q", "--tags", "--prune", "origin"])?;
    for refs in extra {
        // never pruned: a ref that only this clone has may keep work
        git(clone, &["fetch", "-q", "--no-prune", "origin", refs])?;
    }
    Ok(before)
}

/// What makes the clone's files differ from the default branch of origin.
pub fn differences(clone: &Path, tips: &str) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    if !git(clone, &["status", "--porcelain"])?.is_empty() {
        found.push("the clone has uncommitted changes".to_owned());
    }
    let head = git(clone, &["rev-parse", "HEAD"])?;
    let default = tips.lines().find_map(|line| line.strip_suffix("\tHEAD"));
    if default != Some(head.as_str()) {
        found.push("the clone is not at origin's default branch".to_owned());
    }
    Ok(found)
}
