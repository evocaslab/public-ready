//! `client-names` on throwaway repos: every name and host here is made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use public_ready::checks_history::client_names;
use public_ready::checks_remote::Remote;
use public_ready::{Options, Outcome, State};
use serde_json::Value;
use tempfile::tempdir;

use crate::common::{GOOD, SAFE_IDENTITY, git, good_plus, make_repo, tailnet_host};

/// A client's display name invented for the tests.
const CLIENT: &str = "zorg portal";

fn options(names: &[&str]) -> Options {
    Options {
        client_names: Some(names.iter().map(|&name| name.to_owned()).collect()),
        offline: true,
        ..Options::default()
    }
}

fn check(repo: &Path, options: &Options) -> Outcome {
    client_names(repo, options).expect("the check runs")
}

fn commit(repo: &Path, file: &str, text: &str, message: &str) {
    fs::write(repo.join(file), text).expect("write");
    git(repo, &["add", "-A"], SAFE_IDENTITY);
    git(repo, &["commit", "-q", "-m", message], SAFE_IDENTITY);
}

fn without_origin(repo: &Path) {
    git(repo, &["remote", "remove", "origin"], SAFE_IDENTITY);
}

#[test]
fn a_clean_history_passes() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    without_origin(&repo);
    let outcome = check(&repo, &options(&[CLIENT]));
    assert_eq!(outcome.state, State::Ok, "{outcome:?}");
}

#[test]
fn a_client_name_only_in_an_old_commit_fails_and_is_not_repeated() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[("notes.md", "built for Zorg-Portal\n")]),
        "demo-app",
    );
    commit(&repo, "notes.md", "built for a client\n", "reword");
    let outcome = check(&repo, &options(&[CLIENT]));
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(
        outcome.detail.contains("notes.md (client name)"),
        "{outcome:?}"
    );
    assert!(
        !outcome.detail.to_lowercase().contains("zorg"),
        "{outcome:?}"
    );
}

#[test]
fn a_client_name_only_in_a_tag_message_fails() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    git(
        &repo,
        &["tag", "-a", "v1", "-m", "release for zorg_portal"],
        SAFE_IDENTITY,
    );
    let outcome = check(&repo, &options(&[CLIENT]));
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(outcome.detail.contains("tag at"), "{outcome:?}");
}

#[test]
fn a_tailnet_host_in_a_commit_message_fails_without_any_list() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    commit(
        &repo,
        "a.txt",
        "one\n",
        &format!("deploy to {}", tailnet_host()),
    );
    let outcome = check(&repo, &Options::default());
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(
        outcome.detail.contains("message (tailnet host)"),
        "{outcome:?}"
    );
}

#[test]
fn placeholders_longer_words_and_the_repo_itself_are_not_findings() {
    let tmp = tempdir().expect("tempdir");
    let text = format!(
        "megazorg portals; <host>.{ts}; host.example.{ts}; demo-app\n",
        ts = "ts.net"
    );
    let repo = make_repo(tmp.path(), &good_plus(&[("a.txt", &text)]), "demo-app");
    without_origin(&repo);
    let outcome = check(&repo, &options(&[CLIENT, "demo-app"]));
    assert_eq!(outcome.state, State::Ok, "{outcome:?}");
}

#[test]
fn no_list_and_offline_are_unknown_never_a_pass() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(check(&repo, &Options::default()).state, State::Unknown);
    assert_eq!(check(&repo, &options(&[CLIENT])).state, State::Unknown);
}

/// An origin whose "mirror" is a local repo.
#[derive(Debug)]
struct Origin(PathBuf);

impl Remote for Origin {
    fn gh_get(&self, _path: &str) -> (u16, Option<Value>) {
        (0, None)
    }

    fn http_status(&self, _url: &str) -> u16 {
        0
    }

    fn mirror(&self, _url: &str, into: &Path) -> bool {
        let source = self.0.to_str().expect("utf-8 path");
        let target = into.to_str().expect("utf-8 path");
        git(
            &self.0,
            &["clone", "-q", "--mirror", source, target],
            SAFE_IDENTITY,
        );
        true
    }
}

#[test]
fn a_name_only_on_a_pull_ref_of_origin_fails() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let host = make_repo(&tmp.path().join("host"), &GOOD, "demo-app");
    commit(&host, "old.md", "zorg portal\n", "old root");
    git(
        &host,
        &["update-ref", "refs/pull/1/head", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&host, &["reset", "-q", "--hard", "HEAD~1"], SAFE_IDENTITY);
    let mut wanted = options(&[CLIENT]);
    wanted.offline = false;
    wanted.remote = Some(Arc::new(Origin(host)));
    let outcome = check(&repo, &wanted);
    assert_eq!(outcome.state, State::Fail, "{outcome:?}");
    assert!(outcome.detail.starts_with("on origin only"), "{outcome:?}");
}
