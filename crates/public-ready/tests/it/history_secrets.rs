//! `history-secrets` with the real gitleaks (required on CI, skipped locally when missing): what the checked repo
//! configures is never a clean pass. Every key here is made up.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use public_ready::secrets::history_secrets_with;
use public_ready::{Options, Outcome, State};
use tempfile::{TempDir, tempdir};

use crate::common::{
    GOOD, Origin, SAFE_IDENTITY, git, good_plus, is_ci_value, make_repo, no_gitleaks,
    no_gitleaks_with, without_origin,
};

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

#[test]
fn an_empty_file_does_not_shift_a_later_findings_line_number() {
    if no_gitleaks() {
        return;
    }
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    without_origin(&repo);
    fs::write(repo.join("empty.txt"), "").expect("write");
    let hash = |file: &str| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["hash-object", file])
            .env_remove("GIT_DIR")
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    // `blobs` is scanned in blob-id order, so pick content that sorts after the empty blob (e69de...).
    let empty_id = hash("empty.txt");
    let mut chosen = false;
    for n in 0..256 {
        let text = format!("{} # {n}\n", key_line());
        fs::write(repo.join("leak.txt"), &text).expect("write");
        if hash("leak.txt") > empty_id {
            chosen = true;
            break;
        }
    }
    assert!(chosen, "found a blob id after the empty blob");
    git(&repo, &["add", "-A"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "add files"], SAFE_IDENTITY);
    let outcome = check(&repo, &Options::default());
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(outcome.detail.contains("leak.txt:1"), "{outcome:?}");
    assert!(outcome.detail.contains("place line 1,"), "{outcome:?}");
}

#[test]
fn a_key_across_a_chunk_border_in_a_commit_message_fails() {
    if no_gitleaks() {
        return;
    }
    let secret = format!("AKIA{}", "ABCDEFGHIJKLMNOP");
    // A single key across gitleaks' stdin chunk border must fail, not count as silenced.
    for at in [99_990, 102_390, 124_990, 127_990] {
        let tmp = tempdir().expect("tempdir");
        let repo = make_repo(tmp.path(), &GOOD, "demo-app");
        without_origin(&repo);
        let mut message = "word ".repeat(at / 5);
        message.push_str(&secret);
        message.push(' ');
        message.push_str(&"word ".repeat(10_000));
        let msg_file = tmp.path().join("message.txt");
        fs::write(&msg_file, &message).expect("write message");
        git(
            &repo,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "--cleanup=verbatim",
                "-F",
                msg_file.to_str().expect("utf-8 path"),
            ],
            SAFE_IDENTITY,
        );
        let outcome = check(&repo, &Options::default());
        assert_eq!(outcome.state, State::Fail, "{at}: {outcome:?}");
    }
}

#[test]
fn a_path_allowlist_does_not_hide_findings_in_a_commit_message() {
    if no_gitleaks() {
        return;
    }
    let config = concat!(
        "[extend]\n",
        "useDefault = true\n",
        "[[allowlists]]\n",
        "paths = ['''(^|/)\\.''', '''tmp''', '''[0-9]+''']\n",
        "[[rules]]\n",
        "id = \"own\"\n",
        "regex = '''own-[0-9]{4}'''\n",
    );
    let default_secret = key_line();
    for (message, rule) in [
        ("note own-1234", "own"),
        (default_secret.as_str(), "aws-access-token"),
    ] {
        let tmp = tempdir().expect("tempdir");
        let files = good_plus(&[(".gitleaks.toml", config)]);
        let repo = make_repo(tmp.path(), &files, "demo-app");
        without_origin(&repo);
        git(
            &repo,
            &["commit", "-q", "--allow-empty", "-m", message],
            SAFE_IDENTITY,
        );
        let outcome = check(&repo, &Options::default());
        assert_eq!(outcome.state, State::Fail, "{rule}: {outcome:?}");
        assert!(outcome.detail.contains(rule), "{rule}: {outcome:?}");
        assert!(
            outcome.detail.contains("commit message"),
            "{rule}: {outcome:?}"
        );
    }
}

#[test]
#[should_panic(expected = "required on CI")]
fn a_missing_gitleaks_fails_on_ci() {
    let missing = Path::new("no-such-gitleaks-for-public-ready-tests");
    assert!(!no_gitleaks_with(missing, true));
}

#[test]
fn a_missing_gitleaks_skips_off_ci_and_a_working_one_runs_on_ci() {
    let missing = Path::new("no-such-gitleaks-for-public-ready-tests");
    assert!(no_gitleaks_with(missing, false));
    let tmp = tempdir().expect("tempdir");
    let fake = tmp.path().join("fake-gitleaks");
    fs::write(&fake, "#!/bin/sh\nexit 0\n").expect("write tool");
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod");
    assert!(!no_gitleaks_with(&fake, true));
    for truthy in ["true", "TRUE", "1", "yes", " true "] {
        assert!(is_ci_value(Some(OsStr::new(truthy))), "{truthy}");
    }
    for falsy in ["", "   ", "false", "FALSE", "0"] {
        assert!(!is_ci_value(Some(OsStr::new(falsy))), "{falsy}");
    }
    assert!(!is_ci_value(None));
}

#[test]
fn findings_without_a_report_still_fail() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &good_plus(&[]), "demo-app");
    without_origin(&repo);
    let fake = tmp.path().join("fake-gitleaks");
    // 42 is the exit code asked of gitleaks for "findings"; no report is written
    fs::write(&fake, "#!/bin/sh\nexit 42\n").expect("write tool");
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod");
    let outcome = history_secrets_with(&repo, &Options::default(), &fake).expect("the check runs");
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(
        outcome.detail.contains("a place gitleaks did not report"),
        "{outcome:?}"
    );
}
