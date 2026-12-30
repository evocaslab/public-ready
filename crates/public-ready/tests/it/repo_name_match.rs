//! `private-paths` finds a private repo's name as a whole name only. Every name is made up.

use std::fs;

use crate::common::{GOOD, SAFE_IDENTITY, git, good_plus, make_repo};
use public_ready::checks::private_paths;
use public_ready::{Options, State};
use tempfile::tempdir;

/// Each line of `lines`, alone in a tracked file, must end in `wanted` with `names` listed.
fn assert_each(names: &[&str], lines: &[&str], wanted: State) {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &good_plus(&[("NOTES.md", "-\n")]), "demo-app");
    let options = Options {
        private_names: names.iter().map(|&name| name.to_owned()).collect(),
        quick: true,
        ..Options::default()
    };
    let wrong: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| {
            fs::write(repo.join("NOTES.md"), line).expect("write");
            private_paths(&repo, &options).expect("runs").state != wanted
        })
        .collect();
    assert!(wrong.is_empty(), "wanted {wanted:?} for {wrong:#?}");
}

const NAME: &str = "acmecorp/widget";

#[test]
fn a_name_inside_a_longer_name_is_not_that_repo() {
    assert_each(
        &[NAME],
        &[
            r#""@acmecorp/widget-kit": "1.0.0""#,
            "acmecorp/widgets",
            "acmecorp/widget_kit",
            "acmecorp/widget2",
            "acmecorp/widget--old",
            "notacmecorp/widget",
            "not-acmecorp/widget",
            "not_acmecorp/widget",
            "not.acmecorp/widget",
            "https://github.com/acmecorp/widget-kit/tree/main",
        ],
        State::Ok,
    );
}

#[test]
fn every_real_reference_fails() {
    assert_each(
        &[NAME],
        &[
            "acmecorp/widget",
            "see acmecorp/widget\nnext",
            "acmecorp/widget is where it lives",
            "moved to acmecorp/widget",
            "It came from acmecorp/widget.",
            "It came from acmecorp/widget. Then",
            "wait for acmecorp/widget... later",
            "git diff main..acmecorp/widget",
            "acmecorp/widget...main",
            "ACMECorp/Widget",
            "git clone git@github.com:acmecorp/widget.git",
            "acmecorp/widget.git.",
            "acmecorp/widget.GIT",
            "acmecorp/widget.wiki",
            "acmecorp/widget.wiki.git",
            "acmecorp/widget.atom",
            "registry/acmecorp/widget.yaml",
            "https://example.com/acmecorp/widget.zip",
            "acmecorp/widget.js",
            "acmecorp/widget.git-backup",
            "https://img.shields.io/github/license/acmecorp/widget.svg",
            "https://github.com/acmecorp/widget/issues/1",
            "https://github.com/acmecorp/widget?tab=readme",
            "https://github.com/acmecorp/widget#readme",
            "https://example.com/?q=repo%3Aacmecorp/widget",
            r#"{"body": "see\nacmecorp/widget\n"}"#,
            r#"{"body": "a\tacmecorp/widget"}"#,
            r#""\u0040acmecorp/widget""#,
            r#"import x from "@acmecorp/widget""#,
            "@acmecorp/widget/sub",
            "_acmecorp/widget_",
            "__acmecorp/widget__",
            "**acmecorp/widget**",
            "`acmecorp/widget`",
            "(acmecorp/widget)",
            "acmecorp/widget's history",
            "- acmecorp/widget-",
            "acmecorp/widget,acmecorp/other",
            "acmecorp/widget acmecorp/widget-kit",
            "acmecorp/widget-kit acmecorp/widget",
            "acmecorp/widget-kit,acmecorp/widget",
            "жacmecorp/widgetж",
        ],
        State::Fail,
    );
}

#[test]
fn one_private_name_may_start_another() {
    let names = [NAME, "acmecorp/widget-kit"];
    assert_each(
        &names,
        &[
            "acmecorp/widget",
            "acmecorp/widget-kit",
            "@acmecorp/widget-kit/sub",
            "acmecorp/widget-kit.git",
            "acmecorp/widget-kits acmecorp/widget",
        ],
        State::Fail,
    );
    assert_each(&names, &["acmecorp/widget-kits"], State::Ok);
}

#[test]
fn a_match_that_fails_does_not_hide_one_that_starts_inside_it() {
    assert_each(&["go/go"], &["ago/go/go", "x go/go y"], State::Fail);
    assert_each(&["go/go"], &["ago/go-go", "go/gopher"], State::Ok);
}

#[test]
fn history_and_file_names_follow_the_same_rule() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    git(&repo, &["remote", "remove", "origin"], SAFE_IDENTITY);
    let options = Options {
        private_names: vec!["widget".to_owned()],
        ..Options::default()
    };
    fs::write(repo.join("widget-kit.txt"), "-\n").expect("write");
    git(&repo, &["add", "-A"], SAFE_IDENTITY);
    git(
        &repo,
        &["commit", "-q", "-m", "use widget-kit"],
        SAFE_IDENTITY,
    );
    assert_eq!(
        private_paths(&repo, &options).expect("runs").state,
        State::Ok
    );
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "port of widget."],
        SAFE_IDENTITY,
    );
    let result = private_paths(&repo, &options).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("message (private repo name)"),
        "{}",
        result.detail
    );
}
