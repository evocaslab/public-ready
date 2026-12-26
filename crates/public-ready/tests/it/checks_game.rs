//! The four rules of the registry kind `game`, and that no other kind gets them.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use public_ready::checks_remote::Remote;
use public_ready::{Options, Outcome, State, run_checks};
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::common::{good_plus, make_repo};

/// The repo's metadata and one status for every page.
#[derive(Clone, Copy, Debug)]
struct Fake {
    private: bool,
    page: u16,
}

impl Remote for Fake {
    fn gh_get(&self, path: &str) -> (u16, Option<Value>) {
        if path == "repos/acme/demo-app" {
            (200, Some(json!({"private": self.private})))
        } else {
            (404, None)
        }
    }

    fn http_status(&self, _url: &str) -> u16 {
        self.page
    }
}

/// Still private, and no page answers yet.
const BEFORE: Fake = Fake {
    private: true,
    page: 0,
};

const DEPLOY: (&str, &str) = (
    ".github/workflows/deploy.yml",
    "on:\n  push:\n  pull_request:\njobs:\n  site:\n    steps:\n      - run: pnpm exec wrangler deploy\n",
);
const PLAIN: &str = r#"{"name": "demo", "private": true}"#;

fn registry(tmp: &Path, kind: &str) -> PathBuf {
    let shared = tmp.join("registry").join("shared");
    fs::create_dir_all(&shared).expect("create registry");
    let text = format!(
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    kind: {kind}\n    description: A demo for us\n"
    );
    fs::write(shared.join("p.yaml"), text).expect("write registry");
    tmp.join("registry")
}

/// The answer of one check for a repo with `files`, a registry entry of `kind` and the fake network.
fn answer(id: &str, kind: &str, files: &[(&str, &str)], remote: Fake) -> Outcome {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), files, "demo-app");
    let options = Options {
        registry: Some(registry(tmp.path(), kind)),
        remote: Some(Arc::new(remote)),
        ..Options::default()
    };
    run_checks(&repo, &options)
        .into_iter()
        .find(|row| row.id == id)
        .expect("the check ran")
        .outcome
}

#[test]
fn a_game_shows_its_icon_and_says_what_its_name_is() {
    let icon = ("public/icon.svg", "<svg/>");
    let marks = ("TRADEMARKS.md", "The name is ours.");
    let cases = [
        ("game", vec![icon, marks], State::Ok),
        ("game", vec![icon], State::Fail),
        ("game", vec![marks], State::Fail),
        (
            "game",
            vec![("vendor/kit/icon.svg", "<svg/>"), marks],
            State::Fail,
        ),
        ("cli", vec![icon, marks], State::Fail),
    ];
    for (kind, files, expected) in cases {
        let found = answer("brand-kit", kind, &good_plus(&files), BEFORE);
        assert_eq!(found.state, expected, "{kind} {files:?}: {}", found.detail);
    }
}

#[test]
fn a_deploy_stands_for_a_release_only_for_a_game() {
    let check = (
        ".github/workflows/check.yml",
        "on: [push, pull_request]\njobs:\n  check:\n    runs-on: x\n",
    );
    let release = (
        ".github/workflows/release.yml",
        "on:\n  push:\n    tags: ['v*']\njobs:\n  site:\n    runs-on: x\n",
    );
    let commented = (
        DEPLOY.0,
        "on:\n  pull_request:\njobs:\n  site:\n    runs-on: x\n# later: wrangler deploy\n",
    );
    let by_hand = (
        DEPLOY.0,
        "on:\n  workflow_dispatch:\njobs:\n  site:\n    steps:\n      - run: wrangler deploy\n",
    );
    let cases = [
        ("game", vec![DEPLOY], State::Ok),
        ("game", vec![check, by_hand], State::Ok),
        ("game", vec![check, release], State::Ok),
        ("game", vec![release], State::Fail),
        ("game", vec![by_hand], State::Fail),
        ("game", vec![check], State::Fail),
        ("game", vec![commented], State::Fail),
        ("web-app", vec![DEPLOY], State::Fail),
    ];
    for (kind, files, expected) in cases {
        let found = answer("workflows", kind, &good_plus(&files), BEFORE);
        assert_eq!(found.state, expected, "{kind} {files:?}: {}", found.detail);
    }
}

#[test]
fn a_scan_that_waits_for_a_variable_checks_no_game() {
    let release = (
        ".github/workflows/release.yml",
        "on:\n  push:\n    tags: ['v*']\njobs:\n  site:\n    runs-on: x\n",
    );
    let waiting = "on:\n  pull_request:\njobs:\n  scan:\n    if: >-\n      vars.SCAN == 'true'\n    runs-on: x\n";
    let on_a_step = "on:\n  pull_request:\njobs:\n  scan:\n    runs-on: x\n    steps:\n      - run: x\n        if: vars.SCAN\n";
    let one_runs = format!("{waiting}  check:\n    runs-on: x\n");
    let cases = [
        (waiting, State::Fail),
        (on_a_step, State::Ok),
        (one_runs.as_str(), State::Ok),
    ];
    for (scan, expected) in cases {
        let files = good_plus(&[release, (".github/workflows/scan.yml", scan)]);
        let found = answer("workflows", "game", &files, BEFORE);
        assert_eq!(found.state, expected, "{scan}: {}", found.detail);
    }
}

#[test]
fn a_skill_is_asked_of_a_game_with_a_command_or_an_api() {
    let cases = [
        ("game", PLAIN, State::Ok),
        ("game", r#"{"exports": {"./rules": "./r.ts"}}"#, State::Fail),
        ("game", r#"{"bin": {"demo": "./cli.js"}}"#, State::Fail),
        ("game", "not json", State::Unknown),
        ("web-app", PLAIN, State::Fail),
    ];
    for (kind, package, expected) in cases {
        let files = good_plus(&[("package.json", package)]);
        let found = answer("agent-integration", kind, &files, BEFORE);
        assert_eq!(found.state, expected, "{kind} {package}: {}", found.detail);
    }
    let broken = [
        ("package.json", PLAIN),
        ("skills/demo-app/SKILL.md", "no front matter"),
    ];
    let found = answer("agent-integration", "game", &good_plus(&broken), BEFORE);
    assert_eq!(found.state, State::Fail, "a skill that is there is read");
    let bare = answer("agent-integration", "game", &good_plus(&[]), BEFORE);
    assert_eq!(bare.state, State::Fail, "no manifest says what it offers");
}

#[test]
fn a_game_is_documented_where_it_is_played() {
    let license = ("LICENSE", "MIT");
    let link = "# Demo App\nPlay: https://games.evocaslab.com/demo-app/\n";
    let deeper = "# Demo App\nhttps://games.evocaslab.com/demo-app/x\n";
    let public = |page| Fake {
        private: false,
        page,
    };
    let cases = [
        (link, BEFORE, State::Ok),
        (deeper, BEFORE, State::Fail),
        (link, public(200), State::Ok),
        (link, public(404), State::Unknown),
    ];
    for (readme, remote, expected) in cases {
        let files = [license, ("README.md", readme)];
        let found = answer("docs-site", "game", &files, remote);
        assert_eq!(found.state, expected, "{remote:?}: {}", found.detail);
    }
}
