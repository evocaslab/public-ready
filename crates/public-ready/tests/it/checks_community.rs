//! `community-files`: the clone's own files, the owner's `.github` defaults and private vulnerability reporting.
//! The network is a fake [`Remote`]; every name in it is made up.

use std::collections::BTreeMap;

use public_ready::State;
use public_ready::checks_community::community_files;
use public_ready::checks_remote::Remote;
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::common::{GOOD, good_plus, make_repo};

const FORM: &str = "name: Bug\nlabels: [needs-triage]\nbody: []\n";
const LIST_FORM: &str = "name: Idea\nlabels:\n  - enhancement\n  - needs-triage\nbody: []\n";
const CONFIG: &str = "blank_issues_enabled: false\n";

const FULL: [(&str, &str); 8] = [
    (".github/SECURITY.md", "report privately"),
    ("CONTRIBUTING.md", "how"),
    ("docs/SUPPORT.md", "where"),
    ("CODE_OF_CONDUCT.md", "be kind"),
    (".github/pull_request_template.md", "what"),
    (".github/ISSUE_TEMPLATE/config.yml", CONFIG),
    (".github/ISSUE_TEMPLATE/bug.yml", FORM),
    (".github/ISSUE_TEMPLATE/feature.yml", LIST_FORM),
];

/// GitHub answers by path; anything else is a 404.
#[derive(Debug, Default)]
struct Fake {
    json: BTreeMap<&'static str, Value>,
    raw: BTreeMap<String, &'static str>,
    down: bool,
}

impl Remote for Fake {
    fn gh_get(&self, path: &str) -> (u16, Option<Value>) {
        if self.down {
            return (0, None);
        }
        self.json
            .get(path)
            .map_or((404, None), |found| (200, Some(found.clone())))
    }

    fn gh_raw(&self, path: &str) -> Option<String> {
        self.raw.get(path).map(|&text| text.to_owned())
    }

    fn http_status(&self, _url: &str) -> u16 {
        0
    }
}

/// A public repo with reporting on.
fn public() -> Fake {
    Fake {
        json: BTreeMap::from([
            ("repos/acme/demo-app", json!({"private": false})),
            (
                "repos/acme/demo-app/private-vulnerability-reporting",
                json!({"enabled": true}),
            ),
        ]),
        ..Fake::default()
    }
}

/// `public` whose owner's `.github` repo holds [`FULL`]'s files.
fn with_defaults() -> Fake {
    let mut fake = public();
    let tree: Vec<Value> = FULL.iter().map(|(path, _)| json!({"path": path})).collect();
    fake.json
        .insert("repos/acme/.github", json!({"private": false}));
    fake.json.insert(
        "repos/acme/.github/git/trees/HEAD?recursive=1",
        json!({"tree": tree}),
    );
    for (path, text) in FULL {
        fake.raw
            .insert(format!("repos/acme/.github/contents/{path}"), text);
    }
    fake
}

#[test]
fn own_files_are_ok() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &good_plus(&FULL), "demo-app");
    let found = community_files(&repo, Some(&public())).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn without_security_md_and_without_defaults_fails() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &good_plus(&FULL[1..]), "demo-app");
    let found = community_files(&repo, Some(&public())).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert_eq!(found.detail, "missing or off: SECURITY.md");
}

#[test]
fn the_owner_defaults_supply_what_the_clone_lacks() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let found = community_files(&repo, Some(&with_defaults())).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn a_private_defaults_repo_supplies_nothing() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let mut fake = with_defaults();
    fake.json
        .insert("repos/acme/.github", json!({"private": true}));
    let found = community_files(&repo, Some(&fake)).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("SUPPORT.md"), "{}", found.detail);
}

#[test]
fn own_forms_replace_the_default_ones() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[
            (
                ".github/ISSUE_TEMPLATE/config.yml",
                "blank_issues_enabled: true\n",
            ),
            (
                ".github/ISSUE_TEMPLATE/bug.yml",
                "name: Bug\nlabels: [bug]\n",
            ),
        ]),
        "demo-app",
    );
    let found = community_files(&repo, Some(&with_defaults())).expect("runs");
    assert_eq!(found.state, State::Fail);
    for word in ["blank_issues_enabled", "needs-triage", "issue forms"] {
        assert!(found.detail.contains(word), "{}", found.detail);
    }
}

#[test]
fn a_longer_label_is_not_needs_triage_and_local_markdown_templates_hide_the_default_forms() {
    let tmp = tempdir().expect("tempdir");
    let mut files = FULL;
    files[6].1 = "name: Bug\nlabels: [needs-triage-later]\nbody: []\n";
    let longer = make_repo(tmp.path(), &good_plus(&files), "demo-app");
    let found = community_files(&longer, Some(&public())).expect("runs");
    assert!(found.detail.contains("bug.yml"), "{}", found.detail);
    let markdown = make_repo(
        tmp.path(),
        &good_plus(&[(".github/ISSUE_TEMPLATE/bug.md", "# Bug")]),
        "other-app",
    );
    let found = community_files(&markdown, Some(&with_defaults())).expect("runs");
    assert!(found.detail.contains("issue forms"), "{}", found.detail);
}

#[test]
fn reporting_off_fails_and_a_private_repo_is_not_asked() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &good_plus(&FULL), "demo-app");
    let mut off = public();
    off.json.insert(
        "repos/acme/demo-app/private-vulnerability-reporting",
        json!({"enabled": false}),
    );
    let found = community_files(&repo, Some(&off)).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("vulnerability"), "{}", found.detail);
    off.json
        .insert("repos/acme/demo-app", json!({"private": true}));
    let found = community_files(&repo, Some(&off)).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn what_github_cannot_answer_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let full = make_repo(tmp.path(), &good_plus(&FULL), "demo-app");
    let down = Fake {
        down: true,
        ..Fake::default()
    };
    let found = community_files(&full, Some(&down)).expect("runs");
    assert_eq!(found.state, State::Unknown, "{}", found.detail);
    let found = community_files(&full, None).expect("runs");
    assert_eq!(found.state, State::Unknown, "{}", found.detail);
    let bare = make_repo(tmp.path(), &GOOD, "bare-app");
    let found = community_files(&bare, None).expect("runs");
    assert_eq!(found.state, State::Unknown, "{}", found.detail);
}
