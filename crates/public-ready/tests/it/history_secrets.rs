//! `history-secrets` with the real gitleaks, when installed: what the checked repo configures is never a clean pass.
//! Every key here is made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use public_ready::secrets::history_secrets_with;
use public_ready::{Options, Outcome, State};
use tempfile::{TempDir, tempdir};

use crate::common::{GOOD, Origin, SAFE_IDENTITY, git, good_plus, make_repo, without_origin};

fn no_gitleaks() -> bool {
    Command::new("gitleaks").arg("version").output().is_err()
}

fn check(repo: &Path, options: &Options) -> Outcome {
    history_secrets_with(repo, options, Path::new("gitleaks")).expect("the check runs")
}

fn key_line() -> String {
    format!("token = \"AKIA{}\"", "ABCDEFGHIJKLMNOP")
}

/// A repo with no origin that holds a key in `conf.txt` (`tail` ends the key's line) and the `extra` files.
fn leaky(tail: &str, extra: &[(&str, &str)]) -> (TempDir, PathBuf) {
    let tmp = tempdir().expect("tempdir");
    let secret = format!("{}{tail}\n", key_line());
    let mut files = good_plus(extra);
    files.push(("conf.txt", &secret));
    let repo = make_repo(tmp.path(), &files, "demo-app");
    without_origin(&repo);
    (tmp, repo)
}

fn assert_silenced(outcome: &Outcome) {
    assert_eq!(outcome.state, State::Unknown, "{outcome:?}");
    assert!(
        outcome.detail.contains("silenced by the repo") && outcome.detail.contains("conf.txt:1"),
        "{outcome:?}"
    );
    assert!(!outcome.detail.contains("ABCDEF"), "{outcome:?}");
}

#[test]
fn a_finding_the_repo_config_allows_is_silenced_not_ok() {
    if no_gitleaks() {
        return;
    }
    let config = "[extend]\nuseDefault = true\n[[allowlists]]\npaths = ['''conf\\.txt''']\n";
    let (_tmp, repo) = leaky("", &[(".gitleaks.toml", config)]);
    assert_silenced(&check(&repo, &Options::default()));
}

#[test]
fn an_inline_allow_is_silenced_not_ok() {
    if no_gitleaks() {
        return;
    }
    let (_tmp, repo) = leaky(" # gitleaks:allow", &[]);
    assert_silenced(&check(&repo, &Options::default()));
}

#[test]
fn an_ignored_fingerprint_is_silenced_not_ok() {
    if no_gitleaks() {
        return;
    }
    let (_tmp, repo) = leaky("", &[]);
    let head = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "HEAD"])
        .env_remove("GIT_DIR")
        .output()
        .expect("git runs");
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    let ignore: String = ["aws-access-token", "generic-api-key"]
        .iter()
        .flat_map(|rule| [head.as_str(), ":conf.txt:", rule, ":1\n"])
        .collect();
    fs::write(repo.join(".gitleaksignore"), ignore).expect("write");
    assert_silenced(&check(&repo, &Options::default()));
}

#[test]
fn a_file_marked_as_binary_is_still_read() {
    if no_gitleaks() {
        return;
    }
    let (_tmp, repo) = leaky("", &[(".gitattributes", "*.txt -diff\n")]);
    let outcome = check(&repo, &Options::default());
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
}

#[test]
fn a_rule_the_repo_adds_still_fails() {
    if no_gitleaks() {
        return;
    }
    let config = "[[rules]]\nid = \"own\"\nregex = '''own-[0-9]{4}'''\n";
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[(".gitleaks.toml", config), ("a.txt", "own-1234\n")]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    without_origin(&repo);
    let outcome = check(&repo, &Options::default());
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
}

#[test]
fn a_clean_repo_with_its_own_config_passes() {
    if no_gitleaks() {
        return;
    }
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[(".gitleaks.toml", "[extend]\nuseDefault = true\n")]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    without_origin(&repo);
    let outcome = check(&repo, &Options::default());
    assert_eq!(outcome.state, State::Ok, "{outcome:?}");
}

#[test]
fn a_key_only_on_a_pull_ref_of_origin_fails() {
    if no_gitleaks() {
        return;
    }
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let host = make_repo(&tmp.path().join("host"), &GOOD, "demo-app");
    let options = Options {
        remote: Some(Arc::new(Origin(host.clone()))),
        ..Options::default()
    };
    let outcome = check(&repo, &options);
    assert_eq!(outcome.state, State::Ok, "{outcome:?}");
    fs::write(host.join("conf.txt"), key_line()).expect("write");
    git(&host, &["add", "-A"], SAFE_IDENTITY);
    git(&host, &["commit", "-q", "-m", "try"], SAFE_IDENTITY);
    git(
        &host,
        &["update-ref", "refs/pull/1/head", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&host, &["reset", "-q", "--hard", "HEAD~1"], SAFE_IDENTITY);
    let outcome = check(&repo, &options);
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(outcome.detail.contains("origin"), "{outcome:?}");
}

#[test]
fn an_origin_that_is_not_read_is_unknown() {
    if no_gitleaks() {
        return;
    }
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let options = Options {
        offline: true,
        ..Options::default()
    };
    let outcome = check(&repo, &options);
    assert_eq!(outcome.state, State::Unknown, "{outcome:?}");
    assert!(outcome.detail.contains("--offline"), "{outcome:?}");
}
