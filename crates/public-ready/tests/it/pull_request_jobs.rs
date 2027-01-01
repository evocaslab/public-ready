//! Which checks a ruleset can require.

use std::fs;

use public_ready::runners::pull_request_jobs;

use crate::common::{SAFE_IDENTITY, git};

#[test]
fn only_jobs_that_report_on_pull_requests_are_named() {
    let folder = tempfile::tempdir().expect("a folder");
    let repo = folder.path();
    let flows = repo.join(".github/workflows");
    fs::create_dir_all(&flows).expect("folders");
    git(repo, &["init", "-q"], SAFE_IDENTITY);
    for (file, text) in [
        (
            "word.yml",
            "on: pull_request\njobs:\n  lint:\n    runs-on: ubuntu-latest\n",
        ),
        (
            "list.yaml",
            "on: [push, pull_request]\njobs:\n  a:\n    name: all tests\n    runs-on: ubuntu-latest\n",
        ),
        (
            "key.yml",
            "on:\n  pull_request:\njobs:\n  gate:\n    runs-on: ubuntu-latest\n  called:\n    uses: ./.github/workflows/word.yml\n",
        ),
        (
            "push.yml",
            "on: push\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n",
        ),
    ] {
        fs::write(flows.join(file), text).expect("a workflow");
    }
    git(repo, &["add", "-A"], SAFE_IDENTITY);
    git(repo, &["commit", "-q", "-m", "flows"], SAFE_IDENTITY);
    let found = pull_request_jobs(repo).expect("the workflows are read");
    let found: Vec<_> = found.iter().map(String::as_str).collect();
    assert_eq!(found, ["all tests", "gate", "lint"]);
}
