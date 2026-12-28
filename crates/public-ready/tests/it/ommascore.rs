//! `check --format ommascore`: one `check-result/1` record per check and the `strict@1` verdict as the exit code.

use std::path::Path;
use std::process::{Command, Output};

use ommascore_core::{CheckResult, Outcome as Recorded};
use public_ready::{CHECK_IDS, Outcome, QUICK_IDS, Row, ommascore};
use tempfile::tempdir;

use crate::common::{FIXTURE_PRIVATE_NAME, GOOD, make_repo};

fn run(args: &[&str], repo: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .arg("check")
        .arg(repo)
        .args(args)
        .output()
        .expect("the binary runs")
}

/// A names list with a made-up name: without one `private-paths` is unknown.
fn names_list(tmp: &Path) -> String {
    let list = tmp.join("names.txt");
    std::fs::write(&list, format!("{FIXTURE_PRIVATE_NAME}\n")).expect("write the names list");
    list.to_str().expect("utf-8 path").to_owned()
}

/// Every stdout line as a record; the library refuses unknown fields, so this is the shape test too.
fn records(output: &Output) -> Vec<CheckResult> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| {
            let record: CheckResult = serde_json::from_str(line).expect(line);
            record.validate().expect(line);
            record
        })
        .collect()
}

/// `n` rows with the first id, all with `outcome`.
fn rows(n: usize, outcome: &Outcome) -> Vec<Row> {
    (0..n)
        .map(|_| Row {
            id: CHECK_IDS[0],
            outcome: outcome.clone(),
        })
        .collect()
}

fn exit_code(rows: &[Row]) -> u8 {
    let records = ommascore::records("acme/demo-app", rows);
    let verdict = ommascore::judge(&records).expect("a verdict");
    ommascore::exit_code(&records, &verdict)
}

#[test]
fn one_record_per_check_in_output_order() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = run(&["--offline", "--format", "ommascore"], &repo);
    let records = records(&out);
    let ids: Vec<&str> = records.iter().map(|r| r.check.as_str()).collect();
    assert_eq!(ids, CHECK_IDS);
    for record in &records {
        assert_eq!(record.subject, "acme/demo-app");
        let checker = record.checker.as_deref().expect("a checker");
        assert!(checker.starts_with("public-ready "), "{checker}");
    }
    let outcome = |id: &str| {
        records
            .iter()
            .find(|r| r.check == id)
            .expect("record")
            .outcome
    };
    assert_eq!(outcome("license-readme"), Recorded::Pass);
    assert_eq!(outcome("brand-kit"), Recorded::Fail);
    assert_eq!(outcome("docs-site"), Recorded::Unknown);
    // The bare fixture fails checks, so strict@1 rejects; the verdict goes to stderr, stdout stays records only.
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("verdict: reject (policy strict@1"), "{err}");
}

#[test]
fn an_accepted_repo_exits_0() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let names = names_list(tmp.path());
    let out = run(
        &[
            "--quick",
            "--format",
            "ommascore",
            "--private-names",
            &names,
        ],
        &repo,
    );
    assert_eq!(records(&out).len(), QUICK_IDS.len());
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(err.starts_with("verdict: accept (policy strict@1"), "{err}");
}

#[test]
fn an_accept_with_an_unknown_check_exits_2() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    // A README that is a link to a missing file cannot be read, so `license-readme` alone is unknown: coverage 80 %, still accepted.
    std::fs::remove_file(repo.join("README.md")).expect("remove README");
    std::os::unix::fs::symlink("missing", repo.join("README.md")).expect("link README");
    let names = names_list(tmp.path());
    let out = run(
        &[
            "--quick",
            "--format",
            "ommascore",
            "--private-names",
            &names,
        ],
        &repo,
    );
    let unknown: Vec<String> = records(&out)
        .into_iter()
        .filter(|record| record.outcome == Recorded::Unknown)
        .map(|record| record.check)
        .collect();
    assert_eq!(unknown, ["license-readme"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.starts_with("verdict: accept (policy strict@1"), "{err}");
    assert_eq!(out.status.code(), Some(2), "{err}");
}

#[test]
fn the_line_output_is_the_default() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let default = run(&["--offline"], &repo);
    let line = run(&["--offline", "--format", "line"], &repo);
    assert_eq!(default.stdout, line.stdout);
    assert_eq!(default.status.code(), line.status.code());
    assert_eq!(String::from_utf8_lossy(&default.stderr), "");
    assert!(
        String::from_utf8_lossy(&default.stdout).ends_with("FAIL acme/demo-app\n"),
        "the verdict line stays"
    );
}

#[test]
fn an_unreadable_input_is_undecidable_not_a_reject() {
    let tmp = tempdir().expect("tempdir");
    let nowhere = tmp.path().join("nowhere");
    let out = run(&["--format", "ommascore"], &nowhere);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let missing = tmp.path().join("missing.txt");
    let missing = missing.to_str().expect("utf-8 path");
    for flag in ["--private-names", "--client-names"] {
        let out = run(&["--format", "ommascore", flag, missing], &repo);
        assert_eq!(out.status.code(), Some(2), "{flag}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "{flag}");
    }
}

#[test]
fn unknown_stays_unknown_and_alone_never_accepts() {
    let unknown = rows(3, &Outcome::unknown("no network"));
    let records = ommascore::records("acme/demo-app", &unknown);
    assert!(records.iter().all(|r| r.outcome == Recorded::Unknown));
    assert_eq!(records[0].evidence.as_deref(), Some("no network"));
    assert_eq!(exit_code(&unknown), 1);
}

#[test]
fn strict_judges_fails_and_coverage() {
    let pass = Outcome::ok("");
    assert_eq!(exit_code(&rows(9, &pass)), 0);
    // One fail rejects, however many pass.
    let mut one_fail = rows(21, &pass);
    one_fail.extend(rows(1, &Outcome::fail("a.md:1")));
    assert_eq!(exit_code(&one_fail), 1);
    // strict@1 asks for 80 % coverage: it accepts a few unknown records (2, never 0), and rejects more.
    let unknown = Outcome::unknown("offline");
    let mut few = rows(8, &pass);
    few.extend(rows(2, &unknown));
    assert_eq!(exit_code(&few), 2);
    let mut many = rows(7, &pass);
    many.extend(rows(3, &unknown));
    assert_eq!(exit_code(&many), 1);
}

#[test]
fn an_empty_detail_has_no_evidence() {
    let records = ommascore::records("acme/demo-app", &rows(1, &Outcome::ok("")));
    assert_eq!(records[0].evidence, None);
}
