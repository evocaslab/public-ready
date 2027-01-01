//! The `licensing` check on throwaway git repos.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common::make_repo;
use public_ready::State;
use public_ready::checks_licensing::licensing_with;
use tempfile::tempdir;

/// The files of a tool repo of owner `acme` that has the whole layout.
const COMPLETE: [(&str, &str); 6] = [
    ("Cargo.toml", "[workspace]\nmembers = []\n"),
    ("LICENSE-MIT", "MIT License\n\nCopyright (c) 2026 ACME\n"),
    ("LICENSE-APACHE", "Apache License\n"),
    ("TRADEMARKS.md", "# Name and logo\n"),
    ("REUSE.toml", "version = 1\n"),
    ("CONTRIBUTING.md", "Commits carry a `Signed-off-by` line.\n"),
];

/// A shell script that exits with `code`, as a fake `reuse`.
fn fake_reuse(dir: &Path, code: i32) -> PathBuf {
    let path = dir.join("fake-reuse");
    fs::write(&path, format!("#!/bin/sh\nexit {code}\n")).expect("write tool");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

/// `COMPLETE` with `change` files added or replaced.
fn outcome_with(change: &[(&str, &str)], reuse_code: Option<i32>) -> public_ready::Outcome {
    let tmp = tempdir().expect("tempdir");
    let mut files: Vec<(&str, &str)> = COMPLETE.to_vec();
    for (name, text) in change {
        files.retain(|(old, _)| old != name);
        files.push((name, text));
    }
    let repo = make_repo(tmp.path(), &files, "demo-app");
    let reuse = reuse_code.map_or_else(
        || PathBuf::from("no-such-tool-for-public-ready-tests"),
        |code| fake_reuse(tmp.path(), code),
    );
    licensing_with(&repo, &reuse).expect("check runs")
}

#[test]
fn a_complete_layout_passes() {
    assert_eq!(outcome_with(&[], Some(0)).state, State::Ok);
}

#[test]
fn a_repo_without_a_manifest_or_a_content_site_is_not_judged() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("README.md", "# demo-app\n")], "demo-app");
    let missing = PathBuf::from("no-such-tool-for-public-ready-tests");
    let outcome = licensing_with(&repo, &missing).expect("check runs");
    assert_eq!(outcome.state, State::Ok);
    let site = outcome_with(&[("LICENSE-CONTENT.md", "CC BY 4.0\n")], None);
    assert_eq!(site.state, State::Ok);
}

#[test]
fn missing_files_are_all_named() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("Cargo.toml", "[workspace]\n")], "demo-app");
    let outcome = licensing_with(&repo, Path::new("reuse")).expect("check runs");
    assert_eq!(outcome.state, State::Fail);
    for wanted in [
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "TRADEMARKS.md",
        "REUSE.toml",
        "DCO",
    ] {
        assert!(outcome.detail.contains(wanted), "{}", outcome.detail);
    }
}

#[test]
fn a_person_as_holder_fails_without_printing_the_name() {
    let text = "Copyright (c) 2026 Jane Example\n";
    let outcome = outcome_with(&[("LICENSE-MIT", text)], Some(0));
    assert_eq!(outcome.state, State::Fail);
    assert!(outcome.detail.contains("holder"), "{}", outcome.detail);
    assert!(!outcome.detail.contains("Jane"), "{}", outcome.detail);
}

#[test]
fn a_licence_without_a_copyright_line_fails() {
    let outcome = outcome_with(&[("LICENSE-MIT", "MIT License\n")], Some(0));
    assert_eq!(outcome.state, State::Fail);
}

#[test]
fn a_failing_reuse_lint_fails() {
    let outcome = outcome_with(&[], Some(1));
    assert_eq!(outcome.state, State::Fail);
    assert!(outcome.detail.contains("reuse lint"), "{}", outcome.detail);
}

#[test]
fn no_reuse_tool_is_unknown_and_a_problem_still_fails() {
    assert_eq!(outcome_with(&[], None).state, State::Unknown);
    let outcome = outcome_with(&[("CONTRIBUTING.md", "Send a patch.\n")], None);
    assert_eq!(outcome.state, State::Fail);
}

#[test]
fn brand_files_must_stay_out_of_packages() {
    let brand = ("brand/logo.svg", "<svg/>");
    let package = "[package]\nname = \"demo\"\n";
    let shipped = outcome_with(&[brand, ("Cargo.toml", package)], Some(0));
    assert!(shipped.detail.contains("Cargo.toml"), "{}", shipped.detail);
    for publish in ["false", "[]"] {
        let unpublished = format!("[package]\nname = \"demo\"\npublish = {publish}\n");
        let outcome = outcome_with(&[brand, ("Cargo.toml", &unpublished)], Some(0));
        assert_eq!(outcome.state, State::Ok);
    }
    let excluded = "[package]\nname = \"demo\"\nexclude = [\"/brand\"]\n";
    assert_eq!(
        outcome_with(&[brand, ("Cargo.toml", excluded)], Some(0)).state,
        State::Ok
    );
    let included = "[package]\nname = \"demo\"\ninclude = [\"src/**\"]\n";
    assert_eq!(
        outcome_with(&[brand, ("Cargo.toml", included)], Some(0)).state,
        State::Ok
    );
    let npm = outcome_with(&[brand, ("package.json", "{\"name\": \"demo\"}")], Some(0));
    assert!(npm.detail.contains("package.json"), "{}", npm.detail);
    let python = "[project]\nname = \"demo\"\n";
    let py = outcome_with(&[brand, ("pyproject.toml", python)], Some(0));
    assert!(py.detail.contains("pyproject.toml"), "{}", py.detail);
}

#[test]
fn a_copyright_line_without_the_sign_counts() {
    for line in ["Copyright 2026 ACME\n", "Copyright 2020-2026, ACME\n"] {
        let outcome = outcome_with(&[("LICENSE-MIT", line)], Some(0));
        assert_eq!(outcome.state, State::Ok, "{line}: {}", outcome.detail);
    }
    let disclaimer = "COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM\n";
    let outcome = outcome_with(&[("LICENSE-MIT", disclaimer)], Some(0));
    assert!(
        outcome.detail.contains("no copyright line"),
        "{}",
        outcome.detail
    );
}
