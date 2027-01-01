//! What is refused, what is done, and in which order.

use std::fs;

use serde_json::json;

use crate::fake::{FLIP, LOCKED, Place, git};

const DEMO: &str = "acme/demo";
const APPLY: [&str; 2] = [DEMO, "--apply"];

#[test]
fn a_dry_run_changes_nothing_and_lists_the_steps() {
    let place = Place::new();
    let (code, out) = place.run(&[DEMO]);
    assert_eq!((code, place.github.writes()), (0, Vec::new()), "{out}");
    assert!(out.contains("ready: acme/demo passes the checks"), "{out}");
    assert!(
        out.contains("would: make acme/demo and its whole history public"),
        "{out}"
    );
    assert!(out.contains("--apply"), "{out}");
}

#[test]
fn apply_switches_protects_and_reads_back() {
    let place = Place::new();
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 0, "{out}");
    assert_eq!(place.github.writes()[0], FLIP);
    assert!(place.github.protected(), "{out}");
    let rules = place.github.rulesets.borrow()[0].to_string();
    assert!(rules.contains(r#""context":"gate""#), "{rules}");
    assert!(out.ends_with("done: acme/demo\n"), "{out}");
}

#[test]
fn a_second_run_changes_nothing() {
    let place = Place::new();
    assert_eq!(place.run(&APPLY).0, 0);
    let before = place.github.writes();
    let (code, out) = place.run(&APPLY);
    assert_eq!((code, place.github.writes()), (0, before), "{out}");
    assert!(out.contains("already on: secret scanning"), "{out}");
}

#[test]
fn every_refusal_is_printed_and_one_stops_all_repos() {
    let place = Place::new();
    place.add("acme/second");
    place.config(
        r#"
        [[check]]
        name = "names"
        run = ["sh", "-c", "case $0 in *second) echo fail names a.txt:1; echo unknown more why; exit 1;; esac", "{slug}"]
        [[check]]
        name = "quiet"
        run = ["sh", "-c", "case $0 in *second) exit 3;; esac", "{clone}"]
        "#,
    );
    let (code, out) = place.run(&[DEMO, "acme/second", "--apply"]);
    assert_eq!((code, place.github.writes()), (1, Vec::new()), "{out}");
    for line in [
        "refused: acme/second: names: fail names a.txt:1",
        "refused: acme/second: names: unknown more why",
        "refused: acme/second: quiet: sh: exit status: 3",
    ] {
        assert!(out.lines().any(|found| found == line), "{line}\n{out}");
    }
    assert!(!out.contains("refused: acme/demo"), "{out}");
}

#[test]
fn two_repos_go_public_in_one_call() {
    let place = Place::new();
    place.add("acme/second");
    let (code, out) = place.run(&[DEMO, "acme/second", DEMO, "--apply"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(*place.github.public.borrow(), [DEMO, "acme/second"]);
}

#[test]
fn a_check_that_cannot_run_is_no_pass() {
    let place = Place::new();
    place.config("ready = [\"no-such-program-here\"]");
    place.refuses(&APPLY, "no-such-program-here could not run");
}

#[test]
fn a_clone_that_is_not_what_goes_public_is_refused() {
    let place = Place::new();
    place.refuses(&["acme/none", "--apply"], "no clone at");

    fs::write(place.clone_of(DEMO).join("new.txt"), "x").expect("a file");
    place.refuses(&APPLY, "uncommitted changes");

    let place = Place::new();
    place.commit(DEMO);
    place.refuses(&APPLY, "not at origin's default branch");
}

#[test]
fn a_clone_of_another_repo_is_refused() {
    let place = Place::new();
    place.add("acme/other");
    let other = place.clone_of("acme/other");
    let other = other.to_str().expect("a path");
    place.refuses(&[DEMO, "--apply", "--clone", other], "is not of this repo");
}

#[test]
fn a_shallow_clone_is_refused() {
    let place = Place::new();
    place.commit(DEMO);
    let clone = place.clone_of(DEMO);
    git(&clone, &["fetch", "-q", "--depth", "1", "origin"]);
    git(&clone, &["reset", "-q", "--hard", "origin/main"]);
    place.refuses(&APPLY, "the clone is shallow");
}

#[test]
fn a_push_while_the_checks_run_keeps_it_private() {
    let place = Place::new();
    place.config(&format!(
        "[[check]]\nname = \"slow\"\nrun = [\"git\", \"-C\", \"{}\", \"branch\", \"late\"]\n",
        place.origin_of(DEMO).display()
    ));
    place.refuses(&APPLY, "origin changed while the checks ran");
}

#[test]
fn a_repo_github_calls_otherwise_is_refused() {
    let place = Place::new();
    let name = "acme/new-name".to_owned();
    place.github.renamed.replace(Some(name));
    place.refuses(&APPLY, "GitHub calls it acme/new-name");
}

#[test]
fn a_repo_without_visibility_is_refused() {
    let place = Place::new();
    place.github.visibility_hidden.set(true);
    place.refuses(&APPLY, "GitHub does not say whether it is public");
}

#[test]
fn a_required_check_without_a_job_is_refused_before_the_switch() {
    let place = Place::new();
    place.config("required_checks = [\"gate\", \"tests\"]");
    place.refuses(&APPLY, "has the job tests");
}

#[test]
fn a_locked_repo_is_waited_for_and_given_up_after_five_minutes() {
    for (locks, code, waited) in [(2, 0, 15), (usize::MAX, 1, 300)] {
        let place = Place::new();
        place.github.error.replace(LOCKED.to_owned());
        place.github.failing.set(locks);
        let (found, out) = place.run(&APPLY);
        let paused: u64 = place.github.paused.borrow().iter().sum();
        assert_eq!((found, paused), (code, waited), "{out}");
        let unfinished = "it is public; not done yet: secret scanning";
        assert_eq!(out.contains(unfinished), code == 1, "{out}");
    }
}

#[test]
fn another_error_stops_at_once_and_a_second_run_finishes() {
    let place = Place::new();
    let error = "gh: Forbidden (HTTP 403)".to_owned();
    place.github.error.replace(error);
    place.github.failing.set(1);
    let (code, out) = place.run(&APPLY);
    assert_eq!((code, place.github.paused.borrow().len()), (1, 0), "{out}");
    assert!(!place.github.protected(), "{out}");
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 0, "{out}");
    assert!(place.github.protected(), "{out}");
}

#[test]
fn a_public_repo_that_fails_a_check_is_protected_but_not_finished() {
    let place = Place::new();
    place.github.public.borrow_mut().push(DEMO.to_owned());
    place.config(
        "ready = [\"false\"]\n[[after_all]]\nname = \"mark\"\nrun = [\"echo\", \"marked\"]\n",
    );
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    assert!(place.github.protected(), "{out}");
    assert!(!out.contains("marked"), "{out}");
    let line = "it is public and protected; fix the checks";
    assert!(out.contains(line), "{out}");
}

#[test]
fn a_dry_run_of_a_public_repo_does_not_refuse_what_apply_sets() {
    let place = Place::new();
    let line = "fail github-settings  off: secret scanning, push protection";
    place.config(&format!(
        "ready = [\"sh\", \"-c\", \"echo '{line}'; exit 1\"]"
    ));
    assert_eq!(place.run(&[DEMO]).0, 1);
    place.github.public.borrow_mut().push(DEMO.to_owned());
    let (code, out) = place.run(&[DEMO]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn a_failed_step_of_yours_is_said_and_the_repo_is_still_protected() {
    let place = Place::new();
    place.config(
        r#"
        [[after_switch]]
        name = "record"
        says = "write it down"
        run = ["sh", "-c", "echo $0 $GO_PUBLIC_APPLY; exit 1", "{slug}"]
        [[after_all]]
        name = "mark"
        run = ["echo", "marked"]
        "#,
    );
    let (code, out) = place.run(&[DEMO]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("would: record: write it down\n"), "{out}");
    assert!(out.contains("would: mark: echo marked\n"), "{out}");
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("record: acme/demo 1\n"), "{out}");
    assert!(out.contains("not done yet: record (above)"), "{out}");
    assert!(place.github.protected(), "{out}");
    assert!(!out.contains("marked") && !out.contains("done: "), "{out}");
}

#[test]
fn a_command_of_the_config_sees_which_repos_are_public() {
    let place = Place::new();
    place.github.public.borrow_mut().push(DEMO.to_owned());
    place.config(
        r#"
        [[check]]
        name = "seen"
        run = ["sh", "-c", "echo fail $GO_PUBLIC_ALREADY_PUBLIC; exit 1"]
        "#,
    );
    let (_, out) = place.run(&[DEMO]);
    assert!(out.contains("seen: fail acme/demo"), "{out}");
}

#[test]
fn a_failed_switch_keeps_it_private_and_sets_nothing() {
    let place = Place::new();
    let error = "gh: Forbidden (HTTP 403)".to_owned();
    place.github.flip_error.replace(Some(error));
    let (code, out) = place.run(&APPLY);
    assert_eq!(
        (code, place.github.writes()),
        (1, vec![FLIP.to_owned()]),
        "{out}"
    );
    assert!(place.github.public.borrow().is_empty(), "{out}");
    let why = "gh could not make it public (gh: Forbidden (HTTP 403))";
    assert!(out.contains(why), "{out}");
    assert!(
        !out.contains("public: acme/demo") && !out.contains("done: "),
        "{out}"
    );
}

#[test]
fn a_setting_that_does_not_read_back_is_not_called_on() {
    for (path, name) in [
        ("", "secret scanning and push protection"),
        (
            "/private-vulnerability-reporting",
            "private vulnerability reports",
        ),
        (
            "/actions/permissions/fork-pr-contributor-approval",
            "approval for outside contributors' workflow runs",
        ),
    ] {
        let place = Place::new();
        place.github.ignored.replace(Some(path));
        let (code, out) = place.run(&APPLY);
        assert_eq!(code, 1, "{out}");
        assert!(
            out.contains("it was set but does not read back as on"),
            "{out}"
        );
        assert!(!out.contains(&format!("on: {name}\n")), "{out}");
        assert!(!out.contains("done: "), "{out}");
    }
}

#[test]
fn a_ruleset_that_does_not_read_back_as_active_is_not_called_on() {
    let place = Place::new();
    place.github.ignored.replace(Some("/rulesets"));
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    let why = "it was set but does not read back as active";
    assert!(out.contains(why), "{out}");
    assert!(
        !out.contains("on: ruleset") && !out.contains("done: "),
        "{out}"
    );
}

#[test]
fn an_inactive_ruleset_is_not_called_protected() {
    let place = Place::new();
    let off = json!({"name": "default branch protected", "enforcement": "disabled"});
    place.github.rulesets.borrow_mut().push(off);
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("it is there and is disabled"), "{out}");
}

#[test]
fn a_ref_named_in_fetch_reaches_the_checks() {
    let place = Place::new();
    let origin = place.origin_of(DEMO);
    git(&origin, &["update-ref", "refs/archive/old", "HEAD"]);
    let check = r#"
        [[check]]
        name = "archive"
        run = ["git", "-C", "{clone}", "rev-parse", "--verify", "refs/archive/old"]
        "#;
    place.config(check);
    assert_eq!(place.run(&[DEMO]).0, 1);
    place.config(&format!(
        "fetch = [\"refs/archive/*:refs/archive/*\"]\n{check}"
    ));
    let (code, out) = place.run(&[DEMO]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn a_public_repo_is_protected_even_when_its_clone_is_refused() {
    let place = Place::new();
    place.github.public.borrow_mut().push(DEMO.to_owned());
    fs::write(place.clone_of(DEMO).join("new.txt"), "x").expect("a file");
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("uncommitted changes"), "{out}");
    assert!(place.github.protected(), "{out}");
}

#[test]
fn a_public_repo_gets_no_ruleset_that_blocks_every_merge() {
    let place = Place::new();
    place.github.public.borrow_mut().push(DEMO.to_owned());
    place.config("required_checks = [\"tests\"]");
    let (code, out) = place.run(&APPLY);
    assert_eq!(code, 1, "{out}");
    assert!(place.github.scanning.get(), "{out}");
    assert!(place.github.rulesets.borrow().is_empty(), "{out}");
    assert!(out.contains("has the job tests"), "{out}");
}
