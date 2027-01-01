//! `self-hosted` on a job that calls a workflow of another repo, read through a fake GitHub.

use std::sync::Arc;

use crate::common::{good_plus, make_repo};
use public_ready::checks_remote::Remote;
use public_ready::runners::{self_hosted, self_hosted_with};
use public_ready::{Options, Outcome, State, run_checks};
use serde_json::{Value, json};
use tempfile::tempdir;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

const SHARED: &str = "on:
  workflow_call:
    inputs:
      runs-on:
        type: string
        default: \"\"
jobs:
  build:
    runs-on: ${{ inputs.runs-on || vars.RUNNER || 'ubuntu-latest' }}
";

/// One repo, `acme/shared`, with one workflow at `SHA`.
#[derive(Debug)]
struct GitHub {
    private: bool,
    workflow: Option<String>,
}

impl Remote for GitHub {
    fn gh_get(&self, path: &str) -> (u16, Option<Value>) {
        if path == "repos/acme/shared" {
            (200, Some(json!({ "private": self.private })))
        } else {
            (404, None)
        }
    }

    fn gh_raw(&self, path: &str) -> Option<String> {
        let file = format!("repos/acme/shared/contents/.github/workflows/build.yml?ref={SHA}");
        self.workflow.clone().filter(|_| path == file)
    }

    fn http_status(&self, _url: &str) -> u16 {
        0
    }
}

fn public(workflow: &str) -> GitHub {
    GitHub {
        private: false,
        workflow: Some(workflow.to_owned()),
    }
}

/// A caller of `uses` with the `with:` lines `with`.
fn caller(uses: &str, with: &str) -> String {
    format!("jobs:\n  a:\n    uses: {uses}\n    with:\n      bin: tool\n{with}")
}

fn pinned() -> String {
    format!("acme/shared/.github/workflows/build.yml@{SHA}")
}

fn judged(flow: &str, github: &GitHub) -> Outcome {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[(".github/workflows/ci.yml", flow)]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    self_hosted_with(&repo, Some(github)).expect("runs")
}

#[test]
fn hosted_called_workflow_passes() {
    let flow = caller(&pinned(), "      runs-on: ubuntu-latest\n");
    let found = judged(&flow, &public(SHARED));
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    let plain = "jobs:\n  b:\n    runs-on: ubuntu-latest\n";
    let found = judged(&caller(&pinned(), ""), &public(plain));
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn standard_line_in_the_called_workflow_passes() {
    let shared = "jobs:\n  b:\n    runs-on: ${{ github.event.repository.private && inputs.runner && fromJSON(inputs.runner) || 'ubuntu-latest' }}\n";
    let found = judged(&caller(&pinned(), ""), &public(shared));
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn default_input_names_the_runner() {
    let hosted = SHARED.replace("default: \"\"", "default: ubuntu-24.04");
    let found = judged(&caller(&pinned(), ""), &public(&hosted));
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    let ours = SHARED.replace("default: \"\"", "default: self-hosted");
    let found = judged(&caller(&pinned(), ""), &public(&ours));
    assert_eq!(found.state, State::Fail, "{}", found.detail);
}

#[test]
fn nothing_passed_falls_to_the_runner_variable() {
    for with in ["", "      runs-on: \"\"\n"] {
        let found = judged(&caller(&pinned(), with), &public(SHARED));
        assert_eq!(found.state, State::Fail, "{}", found.detail);
        assert!(
            found.detail.contains(
                "acme/shared/.github/workflows/build.yml:9 (the RUNNER variable), called at .github/workflows/ci.yml:3"
            ),
            "{}",
            found.detail
        );
    }
}

#[test]
fn self_hosted_passed_or_called_fails() {
    for passed in [
        "self-hosted",
        "[self-hosted, linux]",
        "${{ vars.RUNNER }}",
        "my-box",
    ] {
        let flow = caller(&pinned(), &format!("      runs-on: {passed}\n"));
        let found = judged(&flow, &public(SHARED));
        assert_eq!(found.state, State::Fail, "{passed}: {}", found.detail);
    }
    // A passed input under another name, read by the called workflow.
    let shared = "jobs:\n  b:\n    runs-on: ${{ inputs.machine }}\n";
    let flow = caller(&pinned(), "      Machine: my-box\n");
    let found = judged(&flow, &public(shared));
    assert_eq!(found.state, State::Fail, "{}", found.detail);
    for shared in [
        "jobs:\n  b:\n    runs-on: [self-hosted]\n",
        "jobs:\n  b:\n    runs-on: ${{ vars.RUNNER }}\n",
        "jobs:\n  b:\n    runs-on: ${{ fromJSON(inputs.runner) }}\n",
    ] {
        let found = judged(&caller(&pinned(), ""), &public(shared));
        assert_eq!(found.state, State::Fail, "{shared}: {}", found.detail);
    }
}

#[test]
fn what_cannot_be_read_is_unknown() {
    let tag = "acme/shared/.github/workflows/build.yml@v1".to_owned();
    let branch = "acme/shared/.github/workflows/build.yml@main".to_owned();
    let short = "acme/shared/.github/workflows/build.yml@0123456".to_owned();
    for uses in [tag, branch, short] {
        let found = judged(&caller(&uses, ""), &public(SHARED));
        assert_eq!(found.state, State::Unknown, "{uses}: {}", found.detail);
    }
    let private = GitHub {
        private: true,
        workflow: Some(SHARED.to_owned()),
    };
    let unreadable = GitHub {
        private: false,
        workflow: None,
    };
    let flow = caller(&pinned(), "      runs-on: ubuntu-latest\n");
    for github in [private, unreadable] {
        let found = judged(&flow, &github);
        assert_eq!(found.state, State::Unknown, "{}", found.detail);
    }
    for shared in [
        "jobs: [",
        "name: no jobs\n",
        "jobs:\n  b:\n    uses: ./.github/workflows/next.yml\n",
        "jobs:\n  b:\n    runs-on: ${{ inputs.absent }}\n",
    ] {
        let found = judged(&flow, &public(shared));
        assert_eq!(found.state, State::Unknown, "{shared}: {}", found.detail);
    }
}

#[test]
fn without_the_network_a_call_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let flow = caller(&pinned(), "      runs-on: ubuntu-latest\n");
    let files = good_plus(&[(".github/workflows/ci.yml", &flow)]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    assert_eq!(self_hosted(&repo).expect("runs").state, State::Unknown);
    let state = |offline: bool, quick: bool| {
        let options = Options {
            offline,
            quick,
            remote: Some(Arc::new(public(SHARED))),
            ..Options::default()
        };
        run_checks(&repo, &options)
            .into_iter()
            .find(|row| row.id == "self-hosted")
            .expect("the check runs")
            .outcome
            .state
    };
    assert_eq!(state(false, false), State::Ok);
    assert_eq!(state(true, false), State::Unknown);
    assert_eq!(state(false, true), State::Unknown);
}
