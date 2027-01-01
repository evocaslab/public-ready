//! No way from a public repo to a self-hosted runner.

use serde_json::json;

use crate::fake::{Place, Run};

const DEMO: &str = "acme/demo";

#[test]
fn the_variable_goes_before_the_switch() {
    let place = Place::new();
    place.github.variable.replace(Some("box".to_owned()));
    place.config("drop_variables = [\"RUNNER\"]");
    let (code, out) = place.run(&[DEMO]);
    assert_eq!((code, place.github.writes()), (0, Vec::new()), "{out}");
    assert!(out.contains("would: remove the RUNNER variable"), "{out}");
    let (code, out) = place.run(&[DEMO, "--apply"]);
    assert_eq!(code, 0, "{out}");
    let writes = place.github.writes();
    assert!(writes[0].contains("-X DELETE"), "{writes:?}");
    assert!(writes[1].starts_with("repo edit"), "{writes:?}");
}

#[test]
fn a_deleted_variable_that_still_reads_back_stops_the_switch() {
    let place = Place::new();
    place.github.variable.replace(Some("box".to_owned()));
    place
        .github
        .ignored
        .replace(Some("/actions/variables/RUNNER"));
    place.config("drop_variables = [\"RUNNER\"]");
    let (code, out) = place.run(&[DEMO, "--apply"]);
    assert_eq!(code, 1, "{out}");
    let why = "the RUNNER variable was deleted but still reads back as set";
    assert!(out.contains(why), "{out}");
    assert!(place.github.public.borrow().is_empty(), "{out}");
    assert!(!out.contains("removed: "), "{out}");
}

#[test]
fn a_group_that_serves_the_repo_or_cannot_be_read_refuses() {
    let group = |name: &str, seen: &str, public: bool| json!({"id": 3, "name": name, "visibility": seen, "allows_public_repositories": public});
    for (groups, why) in [
        (Some(vec![group("open", "all", true)]), "open"),
        (Some(vec![group("chosen", "selected", false)]), "chosen"),
        (None, "could not be read"),
    ] {
        let place = Place::new();
        place.github.groups.replace(groups);
        place.refuses(&[DEMO, "--apply"], why);
    }
    let place = Place::new();
    let harmless = vec![
        group("inner", "all", false),
        group("closed", "private", true),
    ];
    place.github.groups.replace(Some(harmless));
    assert_eq!(place.run(&[DEMO]).0, 0);
}

#[test]
fn a_waiting_run_is_restarted_on_hosted_runners() {
    for (after, expected) in [
        ("ubuntu-latest", "restarted: run 7 of acme/demo"),
        ("box", "warning: acme/demo: run 7 was not restarted"),
    ] {
        let place = Place::new();
        place.github.run.replace(Some(Run {
            status: "queued".to_owned(),
            label: "box".to_owned(),
            after: after.to_owned(),
        }));
        place.config("restart_runs = true");
        let (code, out) = place.run(&[DEMO, "--apply"]);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains(expected), "{out}");
    }
}

#[test]
fn a_variable_that_cannot_be_read_refuses_but_a_public_repo_is_still_protected() {
    let place = Place::new();
    place.config("drop_variables = [\"RUNNER\"]");
    place.github.variables_hidden.set(true);
    place.refuses(&[DEMO, "--apply"], "the RUNNER variable could not be read");
    place.github.public.borrow_mut().push(DEMO.to_owned());
    let (code, out) = place.run(&[DEMO, "--apply"]);
    assert_eq!(code, 1, "{out}");
    assert!(place.github.protected(), "{out}");
}
