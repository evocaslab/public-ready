//! The binary end to end: output lines, exit codes and the private-names input.

use std::fs;
use std::process::{Command, Output};

use crate::common::{FIXTURE_PRIVATE_NAME, GOOD, good_plus, make_repo};
use public_ready::CHECK_IDS;
use tempfile::tempdir;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .args(args)
        .output()
        .expect("the binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn version_names_the_release_and_the_build() {
    let text = stdout(&run(&["--version"]));
    let prefix = concat!("public-ready ", env!("CARGO_PKG_VERSION"), " (");
    assert!(
        text.starts_with(prefix) && text.trim_end().ends_with(')'),
        "{text}"
    );
}

#[test]
fn a_failing_check_exits_1() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &[("README.md", "# Demo App")], "demo-app");
    let out = run(&["check", repo.to_str().expect("utf-8 path"), "--offline"]);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("fail    license-readme"), "{text}");
    assert!(text.contains("FAIL acme/demo-app"), "{text}");
}

#[test]
fn an_unported_check_is_unknown_and_never_passes() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = run(&["check", repo.to_str().expect("utf-8 path"), "--offline"]);
    let text = stdout(&out);
    // The bare fixture lacks a brand kit, workflows and the rest, so the verdict is a fail, not unknown.
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("ok      license-readme"), "{text}");
    assert!(
        text.contains("unknown ommascan-scan      no ommascan in a workflow"),
        "{text}"
    );
    assert!(
        text.contains("ok      names              naming-prefixed-names: n.a."),
        "{text}"
    );
    assert!(text.contains("FAIL acme/demo-app"), "{text}");
    // One line per check, then the verdict line.
    assert_eq!(text.lines().count(), CHECK_IDS.len() + 1, "{text}");
}

#[test]
fn json_reports_every_check_with_the_same_exit_code() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = run(&[
        "check",
        repo.to_str().expect("utf-8 path"),
        "--offline",
        "--json",
    ]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["tool"], "public-ready");
    assert_eq!(report["repo"], "acme/demo-app");
    assert_eq!(report["verdict"], "fail");
    assert_eq!(report["exit_code"], 1);
    let results = report["results"].as_array().expect("a results list");
    assert_eq!(results.len(), CHECK_IDS.len(), "{report}");
    assert_eq!(results[0]["check"], CHECK_IDS[0]);
    assert!(
        results
            .iter()
            .all(|row| matches!(row["status"].as_str(), Some("ok" | "fail" | "unknown"))),
        "{report}"
    );
}

#[test]
fn agent_help_names_the_report_keys() {
    let out = run(&["agent-help"]);
    let text = stdout(&out);
    assert_eq!(out.status.code(), Some(0), "{text}");
    for word in [
        "--json",
        "--format ommascore",
        "schema_version",
        "exit_code",
        "unknown",
    ] {
        assert!(text.contains(word), "{word} missing: {text}");
    }
}

#[test]
fn json_and_format_together_are_a_usage_error() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    for format in ["ommascore", "line"] {
        let out = run(&[
            "check",
            repo.to_str().expect("utf-8 path"),
            "--offline",
            "--json",
            "--format",
            format,
        ]);
        let problem = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{problem}");
        assert!(problem.contains("cannot be used with"), "{problem}");
        assert!(stdout(&out).is_empty(), "{}", stdout(&out));
    }
}

#[test]
fn offline_and_missing_inputs_print_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let text = stdout(&run(&[
        "check",
        repo.to_str().expect("utf-8 path"),
        "--offline",
    ]));
    for id in [
        "github-description",
        "github-settings",
        "old-runs",
        "docs-site",
    ] {
        assert!(text.contains(&format!("unknown {id}")), "{text}");
    }
    assert!(text.contains("offline: not read"), "{text}");
    assert!(
        text.contains("unknown registry-plan      no --registry folder"),
        "{text}"
    );
    assert!(
        text.contains("unknown public-profile     no --scanner binary"),
        "{text}"
    );
}

#[test]
fn the_verdict_is_fail_over_unknown_over_ready() {
    use public_ready::{Outcome, Row, verdict};
    let row = |outcome| Row {
        id: "emails",
        outcome,
    };
    assert_eq!(
        verdict(&[row(Outcome::ok("a")), row(Outcome::ok("b"))]),
        ("READY", 0)
    );
    assert_eq!(
        verdict(&[row(Outcome::ok("a")), row(Outcome::unknown("b"))]),
        ("UNKNOWN", 2)
    );
    assert_eq!(
        verdict(&[row(Outcome::unknown("a")), row(Outcome::fail("b"))]),
        ("FAIL", 1)
    );
}

#[test]
fn a_registry_folder_feeds_registry_plan() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let shared = tmp.path().join("reg").join("shared");
    fs::create_dir_all(&shared).expect("create registry");
    fs::write(
        shared.join("p.yaml"),
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    description: a demo\n",
    )
    .expect("write registry");
    let out = run(&[
        "check",
        repo.to_str().expect("utf-8 path"),
        "--offline",
        "--registry",
        tmp.path().join("reg").to_str().expect("utf-8 path"),
    ]);
    let text = stdout(&out);
    assert!(text.contains("ok      registry-plan"), "{text}");
}

#[test]
fn the_private_names_file_is_the_only_source_of_names() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("forked from {FIXTURE_PRIVATE_NAME}\n");
    let repo = make_repo(tmp.path(), &good_plus(&[("NOTES.md", &note)]), "demo-app");
    let folder = repo.to_str().expect("utf-8 path");
    let without = stdout(&run(&["check", folder]));
    assert!(without.contains("unknown private-paths"), "{without}");

    let list = tmp.path().join("names.txt");
    fs::write(
        &list,
        format!("# invented fixture list\n\n{FIXTURE_PRIVATE_NAME}\n"),
    )
    .expect("write list");
    let with = run(&[
        "check",
        folder,
        "--private-names",
        list.to_str().expect("utf-8 path"),
    ]);
    let text = stdout(&with);
    assert_eq!(with.status.code(), Some(1), "{text}");
    assert!(text.contains("fail    private-paths"), "{text}");
    assert!(text.contains("NOTES.md:1 (private repo name)"), "{text}");
    assert!(!text.contains("widget"), "{text}");
}

#[test]
fn an_unreadable_names_file_or_repo_exits_1() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let folder = repo.to_str().expect("utf-8 path");
    let missing = tmp.path().join("missing.txt");
    let out = run(&[
        "check",
        folder,
        "--private-names",
        missing.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
    let nowhere = tmp.path().join("nowhere");
    let out = run(&["check", nowhere.to_str().expect("utf-8 path")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown repo"));
}

#[test]
fn quick_runs_only_the_cheap_checks() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = run(&["check", repo.to_str().expect("utf-8 path"), "--quick"]);
    let text = stdout(&out);
    assert_eq!(
        text.lines().count(),
        public_ready::QUICK_IDS.len() + 1,
        "{text}"
    );
    assert!(text.contains("license-readme"), "{text}");
    assert!(!text.contains("history-secrets"), "{text}");
    assert!(!text.contains("docs-site"), "{text}");
}

#[test]
fn is_public_reads_the_registry_marks() {
    let tmp = tempdir().expect("tempdir");
    let shared = tmp.path().join("reg").join("shared");
    fs::create_dir_all(&shared).expect("create registry");
    fs::write(
        shared.join("p.yaml"),
        "repos:\n  - url: https://github.com/acme/open-app.git\n    public: true\n  - url: https://github.com/acme/shut-app.git\n",
    )
    .expect("write registry");
    let reg = tmp.path().join("reg");
    let reg = reg.to_str().expect("utf-8 path");
    let open = run(&["is-public", "Acme/Open-App", "--registry", reg]);
    assert_eq!(open.status.code(), Some(0), "{}", stdout(&open));
    let shut = run(&["is-public", "acme/shut-app", "--registry", reg]);
    assert_eq!(shut.status.code(), Some(1), "{}", stdout(&shut));
    let none = run(&["is-public", "acme/other", "--registry", reg]);
    assert_eq!(none.status.code(), Some(1));
}
