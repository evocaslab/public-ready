//! `private-names`: whole-word matching, exceptions, tree, history and staged scans; every name here is made up.

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use crate::common::{SAFE_IDENTITY, git, make_repo};
use public_ready::private_names::{DenyList, TreeOptions, history_hits, tree_hits};
use tempfile::tempdir;

fn deny(text: &str) -> DenyList {
    DenyList::parse(text).expect("the deny-list parses")
}

#[test]
fn a_name_is_a_whole_word_in_any_case() {
    let list = deny(r#"names = ["acme corp"]"#);
    assert_eq!(
        list.scan("a\nsee ACME Corp here\nacme corporation\n_acme corp"),
        [(2, 1)]
    );
    // A match inside a word must not hide a later one that overlaps it.
    assert_eq!(deny(r#"names = ["aa"]"#).scan("baa aa"), [(1, 1)]);
    assert_eq!(
        deny(r#"names = ["iris"]"#).scan("\u{130}r\u{131}s"),
        [(1, 1)]
    );
    assert_eq!(
        deny(r#"names = ["straße"]"#).scan("STRA\u{1E9E}E"),
        [(1, 1)]
    );
}

#[test]
fn a_pattern_matches_anywhere_and_follows_the_names() {
    let list = deny("names = [\"zorblax\"]\npatterns = ['x-[a-z]+']");
    assert_eq!(list.scan("prex-ab"), [(1, 2)]);
    assert_eq!(list.rule_count(), 2);
    let around = deny(r"patterns = ['(?<!un)zorblax(?!-ok)']");
    assert_eq!(around.scan("unzorblax\nzorblax-ok\nZorblax here"), [(3, 1)]);
}

#[test]
fn a_bad_list_is_an_error_that_quotes_nothing() {
    for text in [
        "",
        "names = []",
        "names = [1]",
        "secretname = [",
        "other = [\"x\"]",
        "patterns = ['zorblax(?=']",
    ] {
        let message = DenyList::parse(text).expect_err(text).to_string();
        assert!(
            !message.contains("zorblax") && !message.contains("secretname"),
            "{message}"
        );
    }
}

#[test]
fn tree_reports_paths_and_lines_and_applies_exceptions_on_request() {
    let tmp = tempdir().expect("tempdir");
    let files = [("zorblax.md", "owner: Zorblax\n"), ("b.md", "clean\n")];
    let repo = make_repo(tmp.path(), &files, "demo-app");
    let list = deny("names = [\"zorblax\"]\n[exceptions]\n\"zorblax.md\" = [\"Zorblax\"]");
    let all = tree_hits(&repo, &list, &TreeOptions::default()).expect("tree");
    assert_eq!(all, ["zorblax.md: path rule#1", "zorblax.md:1: rule#1"]);
    let options = TreeOptions {
        only: None,
        apply_exceptions: true,
    };
    let allowed = tree_hits(&repo, &list, &options).expect("tree");
    assert_eq!(allowed, ["zorblax.md: path rule#1"]);
    let options = TreeOptions {
        only: Some(BTreeMap::from([("b.md".to_owned(), String::new())])),
        apply_exceptions: false,
    };
    let none = tree_hits(&repo, &list, &options).expect("tree");
    assert_eq!(none, Vec::<String>::new());
}

#[test]
fn history_finds_messages_and_diffs_of_removed_content() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("a.md", "client: ZORBLAX\n")], "demo-app");
    fs::remove_file(repo.join("a.md")).expect("remove");
    git(
        &repo,
        &["commit", "-q", "-a", "-m", "drop zorblax"],
        SAFE_IDENTITY,
    );
    let hits = history_hits(&repo, &deny(r#"names = ["zorblax"]"#)).expect("history");
    let kinds: Vec<&str> = hits
        .iter()
        .filter_map(|hit| hit.rsplit(' ').next())
        .collect();
    assert_eq!(hits.len(), 3, "{hits:?}");
    assert_eq!(kinds.iter().filter(|kind| **kind == "diff").count(), 2);
    assert_eq!(kinds.iter().filter(|kind| **kind == "message").count(), 1);
}

#[test]
fn staged_flags_only_what_the_base_does_not_hold() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("a.md", "owner: Zorblax\n")], "demo-app");
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&repo, &["rm", "-q", "a.md"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "gone"], SAFE_IDENTITY);
    let list = tmp.path().join("deny.toml");
    fs::write(&list, r#"names = ["zorblax"]"#).expect("write the list");
    let stage = |text: &str| {
        fs::write(repo.join("a.md"), text).expect("write");
        git(&repo, &["add", "-A"], SAFE_IDENTITY);
        // A hook that runs the tests exports its own index; the binary must read this repo's.
        let out = Command::new(env!("CARGO_BIN_EXE_public-ready"))
            .args(["private-names", "staged"])
            .arg(&repo)
            .arg("--deny-list")
            .arg(&list)
            .env_remove("GIT_INDEX_FILE")
            // A foreign repository must not win over the folder named.
            .env("GIT_DIR", tmp.path().join("elsewhere"))
            .output()
            .expect("the binary runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(stage("owner: Zorblax\n"), "");
    assert_eq!(
        stage("owner: Zorblax\n++new: Zorblax\n"),
        "a.md: added line rule#1\n"
    );
}

#[test]
fn the_command_exits_1_on_a_hit_and_2_without_a_list() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("a.md", "zorblax\n")], "demo-app");
    let list = tmp.path().join("deny.toml");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_public-ready"))
            .arg("private-names")
            .args(args)
            .arg("--deny-list")
            .arg(&list)
            .output()
            .expect("the binary runs")
    };
    let folder = repo.to_str().expect("utf-8 path");
    assert_eq!(run(&["tree", folder]).status.code(), Some(2));
    fs::write(&list, r#"names = ["zorblax"]"#).expect("write the list");
    let found = run(&["tree", folder]);
    assert_eq!(found.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&found.stdout),
        "demo-app: a.md:1: rule#1\ndemo-app: tree 1 hit(s)\n"
    );
    assert_eq!(run(&["rules"]).status.code(), Some(0));
}

#[test]
fn a_pattern_with_a_dotted_or_dotless_i_matches_the_text_it_spells() {
    for pattern in ["\u{130}ris", "\u{131}ris"] {
        let list = deny(&format!("patterns = ['{pattern}']"));
        assert_eq!(list.scan(&format!("{pattern}\nIris")), [(1, 1), (2, 1)]);
    }
}
