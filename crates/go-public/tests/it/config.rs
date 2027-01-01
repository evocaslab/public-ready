//! A config mistake stops the run; it never drops a check in silence.

use go_public::config::parse;

use crate::fake::Place;

#[test]
fn a_mistake_in_the_config_is_named() {
    for (text, why) in [
        ("chekc = []", "unknown key `chekc`"),
        ("check = [\"true\"]", "[[check]] tables"),
        ("[[check]]\nname = \"a\"", "has no `run`"),
        ("[[check]]\nname = \"a\"\nrun = []", "names no program"),
        (
            "[[check]]\nname = \"a\"\nrun = [\"true\"]\nif = \"x\"",
            "unknown key `if`",
        ),
        ("runner_groups = \"no\"", "true or false"),
        ("drop_variables = [\"../x\"]", "no Actions variable name"),
        ("ready = [\"\"]", "not empty"),
        ("ready =", ""),
    ] {
        let found = parse(text).expect_err(text);
        assert!(found.contains(why), "{text}: {found}");
    }
}

#[test]
fn a_wrong_call_ends_with_2_and_touches_nothing() {
    let place = Place::new();
    place.add("acme/second");
    let clone = place.clone_of("acme/demo");
    let clone = clone.to_str().expect("a path");
    for words in [
        vec!["acme"],
        vec!["acme/.."],
        vec!["acme/demo", "acme/second", "--clone", clone],
    ] {
        let (code, out) = place.run(&words);
        assert_eq!(code, 2, "{out}");
        assert!(out.starts_with("error: "), "{out}");
    }
    place.config("nonsense = 1");
    assert_eq!(place.run(&["acme/demo", "--apply"]).0, 2);
    assert!(place.github.calls.borrow().is_empty());
}
