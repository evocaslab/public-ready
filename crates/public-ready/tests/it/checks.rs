//! Each ported check on throwaway git repos (ported from `scripts/repos/test_public_ready.py`).

use std::fs;

use crate::common::{
    FIXTURE_PRIVATE_NAME, GOOD, SAFE_IDENTITY, git, good_plus, home_path, mail, make_repo,
    make_repo_as, private_folder,
};
use public_ready::checks::{emails, license_readme, private_paths};
use public_ready::runners::self_hosted;
use public_ready::{Options, State, run_checks};
use tempfile::tempdir;

/// The tracked files and commit identities only, so no test reads the network.
fn quick(private_names: &[&str]) -> Options {
    Options {
        private_names: private_names.iter().map(|&name| name.to_owned()).collect(),
        quick: true,
        ..Options::default()
    }
}

#[test]
fn clean_repo_passes_the_ported_checks() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(
        private_paths(&repo, &quick(&[FIXTURE_PRIVATE_NAME]))
            .expect("runs")
            .state,
        State::Ok
    );
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Ok);
    assert_eq!(license_readme(&repo).expect("runs").state, State::Ok);
    assert_eq!(self_hosted(&repo).expect("runs").state, State::Ok);
}

#[test]
fn private_folder_and_home_path_fail() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("see {}\nrun {}\n", private_folder(), home_path());
    let repo = make_repo(tmp.path(), &good_plus(&[("docs/a.md", &note)]), "demo-app");
    let result = private_paths(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("docs/a.md:1 (private folder)"),
        "{}",
        result.detail
    );
    assert!(
        result.detail.contains("docs/a.md:2 (home path)"),
        "{}",
        result.detail
    );
}

#[test]
fn private_repo_name_fails_only_with_the_list() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("forked from {}\n", FIXTURE_PRIVATE_NAME.to_uppercase());
    let repo = make_repo(tmp.path(), &good_plus(&[("NOTES.md", &note)]), "demo-app");
    // Without the list the name means nothing to the tool, and nothing is proven.
    assert_eq!(
        private_paths(&repo, &quick(&[])).expect("runs").state,
        State::Unknown
    );
    let result = private_paths(&repo, &quick(&[FIXTURE_PRIVATE_NAME])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("NOTES.md:1 (private repo name)"),
        "{}",
        result.detail
    );
    // The finding names the place, not the name.
    assert!(!result.detail.contains("widget"), "{}", result.detail);
}

#[test]
fn the_repo_may_name_itself() {
    let tmp = tempdir().expect("tempdir");
    let note = "clone https://github.com/acme/demo-app.git\nport of acme/gadget\n";
    let repo = make_repo(tmp.path(), &good_plus(&[("NOTES.md", note)]), "demo-app");
    let own = ["acme/demo-app", "Demo-App"];
    assert_eq!(
        private_paths(&repo, &quick(&own)).expect("runs").state,
        State::Ok
    );
    // Another listed name is still looked for.
    let listed = ["acme/demo-app", "demo-app", "acme/gadget"];
    assert_eq!(
        private_paths(&repo, &quick(&listed)).expect("runs").state,
        State::Fail
    );
}

#[test]
fn many_hits_are_counted() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("{}\n", home_path()).repeat(7);
    let repo = make_repo(tmp.path(), &good_plus(&[("a.md", &note)]), "demo-app");
    let result = private_paths(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.ends_with("(+2 more)"), "{}", result.detail);
}

#[test]
fn personal_email_in_file_fails_but_noreply_passes() {
    let tmp = tempdir().expect("tempdir");
    let text = format!(
        "{}\nok@users.noreply.github.com\n",
        mail("me", "mailbox.io")
    );
    let repo = make_repo(tmp.path(), &good_plus(&[("a.txt", &text)]), "demo-app");
    let result = emails(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("a.txt:1"), "{}", result.detail);
    assert!(!result.detail.contains("a.txt:2"), "{}", result.detail);
}

#[test]
fn reserved_domains_and_escaped_decorators_are_not_emails() {
    let tmp = tempdir().expect("tempdir");
    let text = concat!(
        "a@host.test b@x.invalid c@site.example d@db.internal e@app.localhost f@example.com\n",
        "print(\"done\\n@app.route\")\n",
        "msg = 'x\\t@pytest.fixture'\n",
    );
    let repo = make_repo(tmp.path(), &good_plus(&[("src/a.py", text)]), "demo-app");
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Ok);
    // The reserved name must be the whole label: `test.io` and `mytest` are real domains.
    let bad = format!("{}\n{}\n", mail("me", "test.io"), mail("you", "mytest.com"));
    let repo = make_repo(tmp.path(), &good_plus(&[("a.txt", &bad)]), "bad");
    let result = emails(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("a.txt:1"), "{}", result.detail);
    assert!(result.detail.contains("a.txt:2"), "{}", result.detail);
}

#[test]
fn package_versions_and_lock_files_are_not_emails() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        (
            "package.json",
            r#"{"x": "pkg@1.2.3", "y": "lib@2.0.0-beta.1"}"#,
        ),
        ("app.lock", "me@mailbox.test"),
    ]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Ok);
}

#[test]
fn an_address_at_the_end_of_a_sentence_is_matched() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("write {}.\n", mail("me", "mailbox.io"));
    let repo = make_repo(tmp.path(), &good_plus(&[("a.txt", &note)]), "demo-app");
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Fail);
}

#[test]
fn an_address_after_an_escaped_newline_is_matched() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("\"Hi\\n{}\"\n", mail("me", "mailbox.io"));
    let repo = make_repo(tmp.path(), &good_plus(&[("a.json", &note)]), "demo-app");
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Fail);
}

#[test]
fn commit_author_email_fails() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo_as(tmp.path(), &GOOD, "demo-app", &mail("jane", "mailbox.io"));
    let result = emails(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("commit identity"),
        "{}",
        result.detail
    );
    assert!(!result.detail.contains("mailbox"), "{}", result.detail);
}

#[test]
fn commit_identity_on_another_remote_is_ignored() {
    // A private `history` remote (the old history after a fresh-repo swap) never goes public.
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "old"],
        &mail("jane", "mailbox.io"),
    );
    git(
        &repo,
        &["update-ref", "refs/remotes/history/main", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"], SAFE_IDENTITY);
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Ok);
    git(
        &repo,
        &[
            "update-ref",
            "refs/remotes/origin/old",
            "refs/remotes/history/main",
        ],
        SAFE_IDENTITY,
    );
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Fail);
}

#[test]
fn a_local_backup_ref_does_not_change_the_history_lines() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "wip save"],
        &mail("jane", "mailbox.io"),
    );
    git(
        &repo,
        &["update-ref", "refs/backup/wt/save", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"], SAFE_IDENTITY);
    assert_eq!(emails(&repo, &quick(&[])).expect("runs").state, State::Ok);
}

#[test]
fn a_file_only_on_a_local_backup_ref_is_not_read() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let clean = private_paths(&repo, &quick(&[])).expect("runs").state;
    fs::write(repo.join("wip.txt"), home_path()).expect("write");
    git(&repo, &["add", "wip.txt"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "wip save"], SAFE_IDENTITY);
    git(
        &repo,
        &["update-ref", "refs/backup/wt/save", "HEAD"],
        SAFE_IDENTITY,
    );
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"], SAFE_IDENTITY);
    let result = private_paths(&repo, &quick(&[])).expect("runs");
    assert_eq!(result.state, clean, "{}", result.detail);
}

#[test]
fn license_readme_failures() {
    let cases: [(&[(&str, &str)], &str); 3] = [
        (&[("README.md", "# Demo App")], "no LICENSE"),
        (&[("LICENSE", "MIT")], "no README"),
        (
            &[("LICENSE", "MIT"), ("README.md", "# Something else")],
            "does not name the project",
        ),
    ];
    for (files, expected) in cases {
        let tmp = tempdir().expect("tempdir");
        let repo = make_repo(tmp.path(), files, "demo-app");
        let result = license_readme(&repo).expect("runs");
        assert_eq!(result.state, State::Fail, "{expected}");
        assert!(result.detail.contains(expected), "{}", result.detail);
    }
}

#[test]
fn license_readme_accepts_dual_licence_files() {
    let tmp = tempdir().expect("tempdir");
    let files = [
        ("LICENSE-MIT", "MIT"),
        ("LICENSE-APACHE", "Apache"),
        ("README.md", "# Demo App\n"),
    ];
    let repo = make_repo(tmp.path(), &files, "demo-app");
    let result = license_readme(&repo).expect("runs");
    assert_eq!(result.state, State::Ok);
    assert!(result.detail.contains("LICENSE-MIT"), "{}", result.detail);
}

#[test]
fn license_readme_names_the_repo_not_the_worktree_folder() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let worktree = repo.with_file_name("public-ready");
    fs::rename(&repo, &worktree).expect("rename the folder");
    let result = license_readme(&worktree).expect("runs");
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn self_hosted_runner_fails() {
    let tmp = tempdir().expect("tempdir");
    let flow = "jobs:\n  a:\n    runs-on: [self-hosted, linux]\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    let result = self_hosted(&repo).expect("runs");
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains(".github/workflows/ci.yml:3"),
        "{}",
        result.detail
    );
}

#[test]
fn runner_variable_indirection_fails() {
    let tmp = tempdir().expect("tempdir");
    let flow = "jobs:\n  a:\n    runs-on: ${{ vars.RUNNER || 'ubuntu-latest' }}\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    assert_eq!(self_hosted(&repo).expect("runs").state, State::Fail);
}

/// The state of `self-hosted` for one workflow text.
fn runner_state(flow: &str) -> State {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    self_hosted(&repo).expect("runs").state
}

fn job_on(line: &str) -> String {
    format!("on: push\njobs:\n  a:\n    runs-on: {line}\n")
}

fn called_job_on(line: &str) -> String {
    format!("on:\n  workflow_call:\njobs:\n  a:\n    runs-on: {line}\n")
}

#[test]
fn the_private_only_runner_line_passes() {
    let line = "${{ github.event.repository.private && vars.RUNNER && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}";
    assert_eq!(runner_state(&job_on(line)), State::Ok);
}

#[test]
fn a_reusable_workflow_with_the_private_test_on_its_input_passes() {
    let line = "${{ github.event.repository.private && inputs.runner && fromJSON(inputs.runner) || 'ubuntu-24.04' }}";
    assert_eq!(runner_state(&called_job_on(line)), State::Ok);
}

#[test]
fn the_scheduled_form_passes_and_says_to_remove_the_variable() {
    let line = "${{ (github.event_name == 'schedule' || github.event.repository.private) && vars.RUNNER && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}";
    let tmp = tempdir().expect("tempdir");
    let flow =
        format!("on:\n  schedule:\n    - cron: '1 2 * * *'\njobs:\n  a:\n    runs-on: {line}\n");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/nightly.yml", flow.as_str())]),
        "demo-app",
    );
    let result = self_hosted(&repo).expect("runs");
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert!(
        result.detail.contains("RUNNER variable"),
        "{}",
        result.detail
    );
}

#[test]
fn another_event_joined_to_the_private_test_fails() {
    for condition in [
        "(github.event_name == 'pull_request' || github.event.repository.private)",
        "(github.event_name != 'schedule' || github.event.repository.private)",
        "github.event_name == 'schedule' || github.event.repository.private",
        "(github.event_name == 'schedule' || github.event.repository.private || true)",
    ] {
        let line = format!(
            "${{{{ {condition} && vars.RUNNER && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}}}"
        );
        assert_eq!(runner_state(&job_on(&line)), State::Fail, "{line}");
    }
}

#[test]
fn a_literal_runner_label_fails() {
    assert_eq!(runner_state(&job_on("hq-ci")), State::Fail);
}

#[test]
fn a_runner_line_without_the_private_test_fails() {
    let line = "${{ vars.RUNNER && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}";
    assert_eq!(runner_state(&job_on(line)), State::Fail);
}

#[test]
fn a_private_test_joined_with_or_fails() {
    let line = "${{ (github.event.repository.private || vars.RUNNER) && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}";
    assert_eq!(runner_state(&job_on(line)), State::Fail);
}

#[test]
fn a_private_only_line_with_an_own_fallback_fails() {
    let line = "${{ github.event.repository.private && vars.RUNNER && fromJSON(vars.RUNNER) || 'gpu-box' }}";
    assert_eq!(runner_state(&job_on(line)), State::Fail);
}

#[test]
fn a_reusable_workflow_taking_the_runner_without_the_test_fails() {
    for line in ["${{ inputs.runner }}", "${{ fromJSON(inputs.runner) }}"] {
        assert_eq!(runner_state(&called_job_on(line)), State::Fail, "{line}");
    }
}

#[test]
fn self_hosted_in_a_label_list_fails() {
    let tmp = tempdir().expect("tempdir");
    let flow = "jobs:\n  a:\n    runs-on:\n      - self-hosted\n      - linux\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    assert_eq!(self_hosted(&repo).expect("runs").state, State::Fail);
}

#[test]
fn a_flag_that_names_self_hosted_runners_passes() {
    let tmp = tempdir().expect("tempdir");
    let flow = "jobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: gh attestation verify app --deny-self-hosted-runners\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    let result = self_hosted(&repo).expect("runs");
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn hosted_runner_passes() {
    let tmp = tempdir().expect("tempdir");
    let flow = "jobs:\n  a:\n    runs-on: ubuntu-24.04\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", flow)]),
        "demo-app",
    );
    let result = self_hosted(&repo).expect("runs");
    assert_eq!(result.state, State::Ok);
    assert!(
        result.detail.starts_with("1 workflow(s)"),
        "{}",
        result.detail
    );
}

#[test]
fn redaction_leaves_no_tail_of_a_longer_private_name() {
    let tmp = tempdir().expect("tempdir");
    // `self-hosted` prints the workflow's file name as it is, so the redaction is what hides it.
    let flow = "jobs:\n  a:\n    runs-on: [self-hosted, linux]\n";
    let files = [(".github/workflows/zorblax-vault.yml", flow)];
    let repo = make_repo(tmp.path(), &files, "demo-app");
    let rows = run_checks(&repo, &quick(&["zorblax", "zorblax-vault"]));
    let detail = rows
        .iter()
        .find(|row| row.id == "self-hosted")
        .map(|row| row.outcome.detail.as_str())
        .unwrap_or_default();
    assert!(detail.contains("workflows/[redacted].yml:3"), "{detail}");
}
