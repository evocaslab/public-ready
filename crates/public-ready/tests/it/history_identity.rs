//! `fresh-history`, `identity-leak` and `descriptions`, ported from the pytest cases of `fresh_history.py`,
//! `identity_leak.py` and `public_ready.py`. Every name, host and address in the fixtures is made up.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use public_ready::checks_remote::Remote;
use public_ready::descriptions;
use public_ready::fresh_history;
use public_ready::identity_leak::{self, known_names, machine_names, reasons};
use serde_json::Value;
use tempfile::tempdir;

use crate::common::{SAFE_IDENTITY, git, mail, make_repo, make_repo_as};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn names(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// A repo with `a.txt` and `.env` tracked, two commits (the second empty) and one untracked file.
fn history_repo(tmp: &Path) -> std::path::PathBuf {
    let repo = make_repo(tmp, &[("a.txt", "one\n"), (".env", "X=1\n")], "src");
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "two"],
        SAFE_IDENTITY,
    );
    fs::write(repo.join("untracked.txt"), "x").expect("write untracked file");
    repo
}

fn run_plan(repo: &str, root: &Path) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = fresh_history::plan(repo, root, &mut out, &mut err).expect("plan runs");
    (code, text(&out), text(&err))
}

fn run_apply(repo: &str, target: &Path, root: &Path) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = fresh_history::apply(repo, target, root, &mut out, &mut err).expect("apply runs");
    (code, text(&out), text(&err))
}

#[test]
fn plan_counts_files_and_history_and_changes_nothing() {
    let tmp = tempdir().expect("temp dir");
    let _repo = history_repo(tmp.path());
    let (code, out, _) = run_plan("acme/src", tmp.path());
    assert_eq!(code, 0);
    assert!(out.contains("plan   source acme/src: 2 tracked files copied in one commit"));
    assert!(out.contains("2 commits of history"));
    assert!(out.contains("warn   tracked and private-looking: .env"));
    assert!(out.contains("next   public-ready check <TARGET>"));
    assert!(out.contains("gh repo archive acme/src --yes"));
}

#[test]
fn bare_repo_name_is_looked_up_under_root() {
    let tmp = tempdir().expect("temp dir");
    // Not `src`: a bare name that is a folder in the working directory is taken as that folder first.
    let _repo = make_repo(tmp.path(), &[("a.txt", "one\n")], "widget");
    let (code, out, _) = run_plan("widget", tmp.path());
    assert_eq!(code, 0);
    assert!(out.contains("source acme/widget"));
}

#[test]
fn apply_copies_one_commit_and_verifies() {
    let tmp = tempdir().expect("temp dir");
    let repo = history_repo(tmp.path());
    let target = tmp.path().join("fresh");
    let (code, out, err) = run_apply("acme/src", &target, tmp.path());
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("ok     2 files copied and verified byte for byte into"));
    assert!(out.contains("gh repo archive"));
    assert_eq!(
        fs::read_to_string(target.join("a.txt")).expect("copied"),
        "one\n"
    );
    assert!(!target.join("untracked.txt").exists());
    // A git hook exports GIT_DIR, which beats `-C`: without the clean environment this counts the outer repo.
    let count = Command::new("git")
        .arg("-C")
        .arg(&target)
        .args(["rev-list", "--count", "HEAD"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .expect("git runs");
    assert_eq!(text(&count.stdout).trim(), "1");
    assert!(repo.exists(), "the source is never removed");
}

#[test]
fn apply_commits_a_tracked_file_that_gitignore_names() {
    let tmp = tempdir().expect("temp dir");
    let repo = make_repo(tmp.path(), &[("a.txt", "one\n"), ("kept.log", "k\n")], "ig");
    fs::write(repo.join(".gitignore"), "*.log\n").expect("write");
    git(&repo, &["add", "-A"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "ignore"], SAFE_IDENTITY);
    let target = tmp.path().join("fresh");
    let (code, out, err) = run_apply("acme/ig", &target, tmp.path());
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("ok     3 files"), "{out}");
    let tree = public_ready::git::git(&target, &["ls-tree", "-r", "--name-only", "HEAD"])
        .expect("git runs");
    assert_eq!(tree, ".gitignore\na.txt\nkept.log\n");
}

#[test]
fn apply_fails_when_the_commit_differs_from_the_source() {
    let tmp = tempdir().expect("temp dir");
    let repo = make_repo(tmp.path(), &[("a.txt", "one\n"), ("b.txt", "b\n")], "skip");
    // `git status` does not look at a skip-worktree file, so its local edit is not refused before the copy.
    git(
        &repo,
        &["update-index", "--skip-worktree", "b.txt"],
        SAFE_IDENTITY,
    );
    fs::write(repo.join("b.txt"), "local\n").expect("write");
    let target = tmp.path().join("fresh");
    let (code, out, err) = run_apply("acme/skip", &target, tmp.path());
    assert_eq!(code, 1, "{out}");
    assert!(err.contains("first: b.txt"), "{err}");
}

#[test]
fn apply_refuses_an_existing_target() {
    let tmp = tempdir().expect("temp dir");
    let _repo = history_repo(tmp.path());
    let target = tmp.path().join("fresh");
    fs::create_dir_all(&target).expect("create target");
    let (code, _, err) = run_apply("acme/src", &target, tmp.path());
    assert_eq!(code, 1);
    assert!(err.contains("refused:") && err.contains("exists"));
}

#[test]
fn apply_refuses_a_dirty_source() {
    let tmp = tempdir().expect("temp dir");
    let repo = history_repo(tmp.path());
    fs::write(repo.join("a.txt"), "changed\n").expect("edit tracked file");
    let target = tmp.path().join("fresh");
    let (code, _, err) = run_apply("acme/src", &target, tmp.path());
    assert_eq!(code, 1);
    assert!(err.contains("uncommitted changes"));
    assert!(!target.exists());
}

#[test]
fn unknown_repo_exits_1() {
    let tmp = tempdir().expect("temp dir");
    let (code, _, err) = run_plan("acme/missing", tmp.path());
    assert_eq!(code, 1);
    assert!(err.contains("unknown repo acme/missing"));
    let (code, _, _) = run_apply("acme/missing", &tmp.path().join("fresh"), tmp.path());
    assert_eq!(code, 1);
}

#[test]
fn a_link_is_left_behind_and_named() {
    let tmp = tempdir().expect("temp dir");
    let repo = make_repo(tmp.path(), &[("a.txt", "one\n")], "linked");
    std::os::unix::fs::symlink("a.txt", repo.join("alias")).expect("make link");
    git(&repo, &["add", "-A"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "link"], SAFE_IDENTITY);
    let (_, out, _) = run_plan("acme/linked", tmp.path());
    assert!(out.contains("1 tracked files copied"));
    assert!(out.contains("plan   left behind: alias (link or submodule)"));
}

fn known() -> BTreeSet<String> {
    names(&["box-7", "box-7a1b2c3d"])
}

#[test]
fn allowed_identities_are_not_flagged() {
    for (name, email) in [
        ("claude", "claude@agent.invalid"),
        ("Jane", "12345+jane@users.noreply.github.com"),
        ("web-flow", "noreply@github.com"),
        ("land-batch", "land-batch@hq.local"),
    ] {
        assert!(
            reasons(name, email, &known()).expect("reasons").is_empty(),
            "{name} <{email}>"
        );
    }
}

#[test]
fn leaking_identities_are_flagged_with_a_reason() {
    let local_host = mail("jane", "laptop.local");
    for (name, email, why) in [
        ("claude", "claude@box-7", "known host name"),
        ("box-7", "claude@agent.invalid", "known host name"),
        ("jane", "jane@laptop", "host-like e-mail domain"),
        ("jane", local_host.as_str(), "host-like e-mail domain"),
        ("jane", "jane@(none)", "host-like e-mail domain"),
        (
            "jane",
            "jane@pc-zx81q4h2.example.org",
            "serial-like token in the e-mail domain",
        ),
        (
            "A1B2C3D4E5",
            "claude@agent.invalid",
            "serial-like token in the name",
        ),
    ] {
        let found = reasons(name, email, &known()).expect("reasons");
        assert!(found.contains(&why), "{name} <{email}>: {found:?}");
    }
}

#[test]
fn a_short_known_name_matches_only_a_whole_word() {
    let known = names(&["pc1"]);
    assert!(
        reasons("pc1", "x@agent.invalid", &known)
            .expect("reasons")
            .contains(&"known host name")
    );
    assert_eq!(
        reasons("pc12", "x@agent.invalid", &known)
            .expect("reasons")
            .len(),
        0
    );
}

#[test]
fn known_names_read_machine_ids_and_hostnames() {
    let tmp = tempdir().expect("temp dir");
    let file = tmp.path().join("machines.yaml");
    fs::write(
        &file,
        "machines:\n  - id: Alpha\n    hostnames: [alpha-x9y8z7w6]\n  - id: beta\n    hostnames:\n      - beta-one\n    role: x\nother:\n  - id: ignored\n",
    )
    .expect("write registry");
    let found = known_names(&file, &["Extra".to_owned()], "Lab-Host");
    assert_eq!(
        found,
        names(&[
            "alpha",
            "alpha-x9y8z7w6",
            "beta",
            "beta-one",
            "extra",
            "lab-host"
        ])
    );
    assert_eq!(machine_names("machines:\n  - id: a\n"), ["a"]);
    assert!(known_names(&tmp.path().join("missing.yaml"), &[], "").is_empty());
}

fn run_check(root: &Path, wanted: &[&str]) -> (u8, String) {
    let wanted: Vec<String> = wanted.iter().map(|item| (*item).to_owned()).collect();
    let mut out = Vec::new();
    let code =
        identity_leak::check(root, &wanted, &["box-7".to_owned()], &mut out).expect("check runs");
    (code, text(&out))
}

#[test]
fn check_reports_each_clone_and_exits_1_on_a_leak() {
    let tmp = tempdir().expect("temp dir");
    let _clean = make_repo(tmp.path(), &[("a.txt", "x")], "clean");
    let _dirty = make_repo_as(tmp.path(), &[("a.txt", "x")], "dirty", "claude@box-7");
    let (code, out) = run_check(tmp.path(), &["clean", "dirty"]);
    assert_eq!(code, 1);
    assert!(out.contains("acme/clean: 0"));
    assert!(out.contains("acme/dirty: 1"));
    assert!(out.contains(
        "  1 commit(s): known host name; host-like e-mail domain: claude <claude@box-7>"
    ));
    let (code, out) = run_check(tmp.path(), &["clean"]);
    assert_eq!(code, 0);
    assert!(!out.contains("dirty"));
}

#[test]
fn check_without_names_starts_with_the_root() {
    let tmp = tempdir().expect("temp dir");
    let _clean = make_repo(tmp.path(), &[("a.txt", "x")], "clean");
    let (code, out) = run_check(tmp.path(), &[]);
    assert_eq!(code, 0);
    assert!(out.starts_with("hq: 0\nacme/clean: 0\n"), "{out}");
}

#[test]
fn config_lists_clones_with_a_local_user_section() {
    let tmp = tempdir().expect("temp dir");
    let _clean = make_repo(tmp.path(), &[("a.txt", "x")], "clean");
    let dirty = make_repo(tmp.path(), &[("a.txt", "x")], "dirty");
    git(&dirty, &["config", "user.name", "someone"], SAFE_IDENTITY);
    let mut out = Vec::new();
    let wanted = ["dirty".to_owned()];
    let code = identity_leak::config(tmp.path(), &wanted, &mut out).expect("config runs");
    let out = text(&out);
    assert_eq!(code, 1);
    assert!(out.contains("acme/dirty: local user.name"));
    assert!(out.contains(&format!(
        "  git -C {} config --local --remove-section user",
        dirty.display()
    )));
    assert!(out.contains("1 clone(s) with a [user] section"));
    let mut out = Vec::new();
    let wanted = ["clean".to_owned()];
    assert_eq!(
        identity_leak::config(tmp.path(), &wanted, &mut out).expect("config runs"),
        0
    );
    assert!(text(&out).contains("0 clone(s) with a [user] section"));
}

#[test]
fn clones_skip_worktrees_and_filter_by_name() {
    let tmp = tempdir().expect("temp dir");
    let repo = make_repo(tmp.path(), &[("a.txt", "x")], "main-clone");
    let wt = tmp.path().join("repos").join("acme").join("tree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            wt.to_str().expect("utf8"),
            "-b",
            "side",
        ],
        SAFE_IDENTITY,
    );
    let all = identity_leak::clones(tmp.path(), &[]);
    assert_eq!(all, vec![repo.clone()]);
    assert_eq!(
        identity_leak::clones(tmp.path(), &["acme/main-clone".to_owned()]),
        vec![repo]
    );
    assert_eq!(
        identity_leak::clones(tmp.path(), &["other".to_owned()]).len(),
        0
    );
}

/// A fake `gh repo list`: owners map to their public repos; an unknown owner cannot be read.
#[derive(Debug)]
struct Listing(Vec<(&'static str, Vec<(&'static str, &'static str)>)>);

impl Remote for Listing {
    fn gh_get(&self, _path: &str) -> (u16, Option<Value>) {
        (0, None)
    }

    fn http_status(&self, _url: &str) -> u16 {
        0
    }

    fn public_repos(&self, owner: &str) -> Option<Vec<(String, String)>> {
        self.0
            .iter()
            .find(|(name, _)| *name == owner)
            .map(|(_, rows)| {
                rows.iter()
                    .map(|(slug, text)| ((*slug).to_owned(), (*text).to_owned()))
                    .collect()
            })
    }
}

fn describe(owners: &[&str], registry: Option<&Path>, remote: &Listing) -> (u8, String) {
    let owners: Vec<String> = owners.iter().map(|item| (*item).to_owned()).collect();
    let mut out = Vec::new();
    let code = descriptions::run(&owners, registry, remote, &mut out).expect("descriptions run");
    (code, text(&out))
}

#[test]
fn descriptions_name_each_bad_public_repo() {
    let remote = Listing(vec![(
        "acme",
        vec![
            (
                "acme/good",
                "A small tool that checks repos before they go public.",
            ),
            ("acme/empty", ""),
            ("acme/short", "Tools"),
        ],
    )]);
    let (code, out) = describe(&["acme"], None, &remote);
    assert_eq!(code, 1);
    assert!(out.contains("fail    acme/empty: empty"));
    assert!(out.contains("fail    acme/short: too short ('Tools')"));
    assert!(!out.contains("acme/good"));
    assert!(
        out.ends_with("FAIL descriptions: 2 bad, 0 owner(s) unread\n"),
        "{out}"
    );
}

#[test]
fn descriptions_ok_and_unread_owner() {
    let remote = Listing(vec![(
        "acme",
        vec![(
            "acme/good",
            "A small tool that checks repos before they go public.",
        )],
    )]);
    let (code, out) = describe(&["acme"], None, &remote);
    assert_eq!(code, 0);
    assert_eq!(out, "OK descriptions: 0 bad, 0 owner(s) unread\n");
    let (code, out) = describe(&["acme", "nobody"], None, &remote);
    assert_eq!(code, 2);
    assert!(out.contains("unknown nobody: gh repo list failed"));
    assert!(out.ends_with("UNKNOWN descriptions: 0 bad, 1 owner(s) unread\n"));
}

#[test]
fn descriptions_default_to_registry_owners_and_compare_with_the_registry() {
    let tmp = tempdir().expect("temp dir");
    let shared = tmp.path().join("shared");
    fs::create_dir_all(&shared).expect("create registry");
    fs::write(
        shared.join("a.yaml"),
        "repos:\n  - url: https://github.com/acme/good.git\n    description: The registry sentence for the good repo.\n",
    )
    .expect("write registry");
    assert_eq!(
        descriptions::registry_owners(tmp.path()).expect("owners"),
        ["acme"]
    );
    let remote = Listing(vec![(
        "acme",
        vec![(
            "acme/good",
            "A different sentence about the good repo here.",
        )],
    )]);
    let (code, out) = describe(&[], Some(tmp.path()), &remote);
    assert_eq!(code, 1);
    assert!(out.contains("fail    acme/good: differs from the registry description"));
}

#[test]
fn a_plain_folder_is_an_error_and_not_an_empty_repo() {
    let tmp = tempdir().expect("temp dir");
    fs::write(tmp.path().join("a.txt"), "one\n").expect("write file");
    let folder = tmp.path().to_str().expect("utf-8 path");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let planned = fresh_history::plan(folder, tmp.path(), &mut out, &mut err);
    assert!(planned.is_err(), "{planned:?} {}", text(&out));
    assert!(public_ready::git::tracked_text(tmp.path()).is_err());
}

#[test]
fn descriptions_without_an_owner_are_unknown() {
    let tmp = tempdir().expect("temp dir");
    for registry in [None, Some(tmp.path())] {
        let (code, out) = describe(&[], registry, &Listing(Vec::new()));
        assert_eq!(code, 2, "{out}");
        assert!(out.starts_with("unknown descriptions: no owner"), "{out}");
        assert!(out.ends_with("UNKNOWN descriptions: 0 bad, 0 owner(s) unread\n"));
    }
}
