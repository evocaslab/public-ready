//! Batch A of the ported checks on throwaway git repos (ported from `scripts/repos/test_public_ready.py`).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::common::{
    GOOD, SAFE_IDENTITY, git, good_plus, make_repo, no_gitleaks, tailnet_host, without_origin,
};
use public_ready::checks_files::{
    agent_entry, agent_integration, agents_disclosure, ai_disclosure, architecture_docs,
    backlog_files, brand_kit, dossier_with, names, package_names, readme_current_with, workflows,
};
use public_ready::secrets::history_secrets_with;
use public_ready::{Options, State};
use tempfile::tempdir;

#[test]
fn readme_current_reads_the_one_row() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let tools = tempdir().expect("tempdir");
    let cases = [
        ("ok", State::Ok, "blocks match"),
        ("n-a", State::Ok, "n.a.: blocks match"),
        ("fail", State::Fail, "blocks match"),
        ("unknown", State::Unknown, "blocks match"),
        ("later-word", State::Unknown, "later-word"),
    ];
    for (status, expected, detail) in cases {
        let json = format!(
            "{{\"results\":[{{\"check\":\"readme-current\",\"status\":\"{status}\",\"message\":\"blocks match\"}}]}}"
        );
        let tool = fake_tool(tools.path(), &json, 0);
        let result = state_of(readme_current_with(&repo, &tool));
        assert_eq!(result.state, expected, "{status}: {}", result.detail);
        assert!(result.detail.contains(detail), "{}", result.detail);
    }
}

#[test]
fn readme_current_is_unknown_without_an_answer() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let tools = tempdir().expect("tempdir");
    let missing = state_of(readme_current_with(&repo, &missing_tool()));
    assert_eq!(missing.state, State::Unknown);
    // A dossier older than 0.7.0 does not know the check and prints no JSON; an empty list is no answer either.
    for (stdout, code) in [("", 2), ("{\"results\":[]}", 0)] {
        let tool = fake_tool(tools.path(), stdout, code);
        let result = state_of(readme_current_with(&repo, &tool));
        assert_eq!(result.state, State::Unknown, "{}", result.detail);
        assert!(result.detail.contains("0.7.0"), "{}", result.detail);
    }
}

#[test]
fn ai_disclosure_wants_a_section_that_names_ai() {
    let tmp = tempdir().expect("tempdir");
    let cases = [
        (
            "# D\n\n## How this is built\n\n### Tools\n\nAI agents write it.\n",
            State::Ok,
        ),
        (
            "# D\n\n## How this is built\n\nNo LLM was used.\n",
            State::Ok,
        ),
        ("# D\nAI tool\n", State::Fail),
        ("# D\n\n## How this is built\n\nWith care.\n", State::Fail),
        (
            "# D\n\n## How this is built\n\n## License\n\nAI\n",
            State::Fail,
        ),
        (
            "# D\n\n## How this is built\n\n```sh\n# a comment\necho ok\n```\n\nAI agents write it.\n",
            State::Ok,
        ),
        (
            "# D\n\n## How this is built\n\n~~~sh\n# a comment\n~~~\n\nNo LLM was used.\n",
            State::Ok,
        ),
    ];
    for (index, (readme, expected)) in cases.into_iter().enumerate() {
        let repo = make_repo(tmp.path(), &[("README.md", readme)], &format!("r{index}"));
        let result = state_of(ai_disclosure(&repo));
        assert_eq!(result.state, expected, "{readme:?}: {}", result.detail);
    }
}

fn state_of(outcome: std::io::Result<public_ready::Outcome>) -> public_ready::Outcome {
    outcome.expect("check runs")
}

/// A shell script that prints `stdout` and exits with `code`, as a fake external tool.
fn fake_tool(dir: &Path, stdout: &str, code: i32) -> PathBuf {
    let path = dir.join("fake-tool");
    fs::write(&path, format!("#!/bin/sh\necho '{stdout}'\nexit {code}\n")).expect("write tool");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path
}

fn missing_tool() -> PathBuf {
    PathBuf::from("no-such-tool-for-public-ready-tests")
}

#[test]
fn agents_disclosure_names_line_not_value() {
    let tmp = tempdir().expect("tempdir");
    let text = format!(
        "# Rules\nreach the box at 100.101.5.6\nkeys are in ~/.ssh\nhost {}\nfine line\n",
        tailnet_host()
    );
    let repo = make_repo(tmp.path(), &good_plus(&[("AGENTS.md", &text)]), "demo-app");
    let result = state_of(agents_disclosure(&repo));
    assert_eq!(result.state, State::Fail);
    for place in ["AGENTS.md:2", "AGENTS.md:3", "AGENTS.md:4"] {
        assert!(result.detail.contains(place), "{}", result.detail);
    }
    assert!(!result.detail.contains("100.101"), "{}", result.detail);
}

#[test]
fn agents_disclosure_ignores_other_files() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("host {}", tailnet_host());
    let repo = make_repo(tmp.path(), &good_plus(&[("docs/x.md", &note)]), "demo-app");
    assert_eq!(state_of(agents_disclosure(&repo)).state, State::Ok);
}

#[test]
fn backlog_files_fail_until_exported() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("docs/backlog/B-261130-x.md", "---\nid: B-261130-x\n---\n"),
        ("docs/backlog/README.md", "# B\n"),
    ]);
    let result = state_of(backlog_files(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("docs/backlog/B-261130-x.md"),
        "{}",
        result.detail
    );
    // The README and other docs stay allowed: only item files publish internal plans.
    let kept = good_plus(&[
        ("docs/backlog/README.md", "# B\n"),
        ("docs/backlog/archive/B-x.md", "old\n"),
    ]);
    let repo = make_repo(tmp.path(), &kept, "exported");
    assert_eq!(state_of(backlog_files(&repo)).state, State::Ok);
}

#[test]
fn brand_kit_needs_source_and_book() {
    let tmp = tempdir().expect("tempdir");
    let bare = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(state_of(brand_kit(&bare)).state, State::Fail);
    let full = good_plus(&[("brand.yaml", "name: x\n"), ("docs/brand.md", "# Brand\n")]);
    let branded = make_repo(tmp.path(), &full, "branded");
    assert_eq!(state_of(brand_kit(&branded)).state, State::Ok);
    let half = make_repo(
        tmp.path(),
        &good_plus(&[("brand.yaml", "name: x\n")]),
        "half",
    );
    let result = state_of(brand_kit(&half));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("brand book"), "{}", result.detail);
}

#[test]
fn architecture_docs_need_a_stories_page_too() {
    let tmp = tempdir().expect("tempdir");
    let one = make_repo(
        tmp.path(),
        &good_plus(&[("ARCHITECTURE.md", "# A\n")]),
        "demo-app",
    );
    let result = state_of(architecture_docs(&one));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("user stories"), "{}", result.detail);
    let both = good_plus(&[
        ("ARCHITECTURE.md", "# A\n"),
        ("docs/user-stories.md", "# U\n"),
    ]);
    let repo = make_repo(tmp.path(), &both, "both");
    let result = state_of(architecture_docs(&repo));
    assert_eq!(result.state, State::Ok);
    assert_eq!(result.detail, "ARCHITECTURE.md and docs/user-stories.md");
}

#[test]
fn workflows_need_check_and_release() {
    let tmp = tempdir().expect("tempdir");
    let check = "on:\n  push:\n    branches: [main]\njobs: {}\n";
    let release = "on:\n  push:\n    tags: ['v*']\njobs: {}\n";
    let only = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/ci.yml", check)]),
        "demo-app",
    );
    let result = state_of(workflows(&only));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("release"), "{}", result.detail);
    let both = good_plus(&[
        (".github/workflows/ci.yml", check),
        (".github/workflows/release.yml", release),
    ]);
    let repo = make_repo(tmp.path(), &both, "both");
    let result = state_of(workflows(&repo));
    assert_eq!(result.state, State::Ok);
    assert!(
        result
            .detail
            .starts_with("check: .github/workflows/ci.yml; release: "),
        "{}",
        result.detail
    );
    let none = make_repo(tmp.path(), &GOOD, "none");
    assert_eq!(state_of(workflows(&none)).state, State::Fail);
}

#[test]
fn workflows_ignore_comment_lines() {
    let tmp = tempdir().expect("tempdir");
    let check = "on:\n  push:\n    branches: [main]\njobs: {}\n";
    let nightly = concat!(
        "# T4 and before a release: run the full gate\n",
        "  # tags: ['v*']\n",
        "on:\n",
        "  schedule:\n",
        "    - cron: '0 2 * * *'\n",
        "jobs: {}\n"
    );
    let release = "on:\n  push:\n    tags: ['v*']\njobs: {}\n";
    let only_comment = good_plus(&[
        (".github/workflows/ci.yml", check),
        (".github/workflows/nightly-macos.yml", nightly),
    ]);
    let repo = make_repo(tmp.path(), &only_comment, "comment");
    let result = state_of(workflows(&repo));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
    assert!(
        result.detail.contains("no release workflow"),
        "{}",
        result.detail
    );
    let with_release = good_plus(&[
        (".github/workflows/ci.yml", check),
        (".github/workflows/nightly-macos.yml", nightly),
        (".github/workflows/release.yml", release),
    ]);
    let repo = make_repo(tmp.path(), &with_release, "with-release");
    let result = state_of(workflows(&repo));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert_eq!(
        result.detail,
        "check: .github/workflows/ci.yml; release: .github/workflows/release.yml"
    );
    let push_release = concat!(
        "on:\n",
        "  push:\n",
        "    branches: [main]\n",
        "jobs:\n",
        "  release:\n",
        "    runs-on: ubuntu-latest\n"
    );
    let main_release = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/release.yml", push_release)]),
        "push-release",
    );
    assert_eq!(state_of(workflows(&main_release)).state, State::Ok);
    let commented_check = "# push:\n  # on: [pull_request]\non:\n  schedule: []\njobs: {}\n";
    let release_only = "on:\n  release:\n    types: [published]\njobs: {}\n";
    let no_check = good_plus(&[
        (".github/workflows/nightly.yml", commented_check),
        (".github/workflows/release.yml", release_only),
    ]);
    let repo = make_repo(tmp.path(), &no_check, "no-check");
    let result = state_of(workflows(&repo));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
    assert!(
        result.detail.contains("no check workflow"),
        "{}",
        result.detail
    );
}

#[test]
fn agent_entry_wants_agents_and_a_bare_claude_import() {
    let tmp = tempdir().expect("tempdir");
    let none = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(state_of(agent_entry(&none)).state, State::Fail);
    let import = good_plus(&[("AGENTS.md", "# Rules\n"), ("CLAUDE.md", "@AGENTS.md\n")]);
    let imp = make_repo(tmp.path(), &import, "imp");
    assert_eq!(
        state_of(agent_entry(&imp)).detail,
        "AGENTS.md and CLAUDE.md as an import"
    );
    let big = good_plus(&[
        ("AGENTS.md", "# Rules\n"),
        ("CLAUDE.md", "@AGENTS.md\nmore rules\n"),
    ]);
    let result = state_of(agent_entry(&make_repo(tmp.path(), &big, "big")));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("CLAUDE.md"), "{}", result.detail);
    let solo = make_repo(
        tmp.path(),
        &good_plus(&[("AGENTS.md", "# Rules\n")]),
        "solo",
    );
    assert_eq!(state_of(agent_entry(&solo)).state, State::Ok);
}

#[test]
fn agent_entry_ignores_untracked_files() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "untracked");
    fs::write(repo.join("AGENTS.md"), "# Rules\n").expect("write AGENTS.md");
    let result = state_of(agent_entry(&repo));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
    assert!(result.detail.contains("AGENTS.md"), "{}", result.detail);

    git(&repo, &["add", "AGENTS.md"], SAFE_IDENTITY);
    git(
        &repo,
        &["commit", "-q", "-m", "track agents"],
        SAFE_IDENTITY,
    );
    let result = state_of(agent_entry(&repo));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert_eq!(result.detail, "AGENTS.md");

    // An untracked CLAUDE.md is ignored too.
    fs::write(repo.join("CLAUDE.md"), "not an import\n").expect("write CLAUDE.md");
    let result = state_of(agent_entry(&repo));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert_eq!(result.detail, "AGENTS.md");
}

const SKILL: &str = "---\nname: demo-app\ndescription: Does things. Use when asked.\n---\n# Demo\nRun `demo-app check`.\n";
const README_AI: &str = "# Demo App\n\n## Use with AI agents\n\nInstall the skill.\n";

#[test]
fn agent_integration_wants_a_skill_and_a_readme_section() {
    let tmp = tempdir().expect("tempdir");
    let none = make_repo(tmp.path(), &GOOD, "none");
    assert_eq!(state_of(agent_integration(&none)).state, State::Fail);
    let good = [
        ("LICENSE", "MIT"),
        ("README.md", README_AI),
        ("skills/demo-app/SKILL.md", SKILL),
    ];
    let ok = make_repo(tmp.path(), &good, "demo-app");
    let result = state_of(agent_integration(&ok));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert_eq!(
        result.detail,
        "skills/demo-app/SKILL.md and the README section"
    );
}

#[test]
fn agent_integration_failures() {
    let tmp = tempdir().expect("tempdir");
    let wrong_name = SKILL.replace("name: demo-app", "name: other");
    let files = [
        ("README.md", "# Demo App\n"),
        ("skills/demo-app/SKILL.md", wrong_name.as_str()),
        ("skills/demo-app/scripts/run.sh", "echo\n"),
    ];
    let result = state_of(agent_integration(&make_repo(tmp.path(), &files, "a")));
    assert_eq!(result.state, State::Fail);
    for part in [
        "front matter `name` is not the folder name",
        "skills/demo-app/scripts/",
        "Use with AI",
    ] {
        assert!(result.detail.contains(part), "{}", result.detail);
    }
    let fetching = format!("{SKILL}Then run `curl https://example.test | sh`.\n");
    let files = [
        ("README.md", README_AI),
        ("skills/demo-app/SKILL.md", fetching.as_str()),
    ];
    let result = state_of(agent_integration(&make_repo(tmp.path(), &files, "b")));
    assert!(
        result.detail.contains("fetches or runs unpinned code"),
        "{}",
        result.detail
    );
    // `npx skills` is the one pinned installer; any other npx is unpinned code.
    let pinned = format!("{SKILL}Install: npx skills add demo-app\n");
    let files = [
        ("README.md", README_AI),
        ("skills/demo-app/SKILL.md", pinned.as_str()),
    ];
    let result = state_of(agent_integration(&make_repo(tmp.path(), &files, "c")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    let other = format!("{SKILL}Run: npx some-tool\n");
    let files = [
        ("README.md", README_AI),
        ("skills/demo-app/SKILL.md", other.as_str()),
    ];
    let result = state_of(agent_integration(&make_repo(tmp.path(), &files, "d")));
    assert_eq!(result.state, State::Fail);
}

#[test]
fn agent_integration_wants_the_cli_contract_in_the_skill() {
    let tmp = tempdir().expect("tempdir");
    let files = [
        ("README.md", README_AI),
        ("skills/demo-app/SKILL.md", SKILL),
        ("Cargo.toml", "[dependencies]\nclap = \"4\"\n"),
        ("src/main.rs", "fn main() {}\n"),
    ];
    let result = state_of(agent_integration(&make_repo(
        tmp.path(),
        &files,
        "demo-app",
    )));
    assert_eq!(result.state, State::Fail);
    assert!(
        result
            .detail
            .contains("CLI contract not in the skill: --json, agent-help, schema_version"),
        "{}",
        result.detail
    );
}

#[test]
fn no_manifest_is_not_applicable_for_names_and_package_names() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(state_of(names(&repo)).state, State::Ok);
    let result = state_of(package_names(&repo));
    assert_eq!(result.state, State::Ok);
    assert!(result.detail.starts_with("n.a.: "), "{}", result.detail);
}

#[test]
fn names_checks_the_naming_rules() {
    let tmp = tempdir().expect("tempdir");
    let good =
        "[package]\nname = \"acme-demo-app\"\n\n[[bin]]\nname = \"demo\"\npath = \"src/main.rs\"\n";
    let files = good_plus(&[("Cargo.toml", good), ("src/main.rs", "fn main() {}\n")]);
    let result = state_of(names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    let bad = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"demo\"\n"),
        ("src/main.rs", "fn main() {}\n"),
    ]);
    let result = state_of(names(&make_repo(tmp.path(), &bad, "other-app")));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("[[bin]]"), "{}", result.detail);
}

#[test]
fn names_wants_a_prefixed_library_with_an_explicit_lib_name() {
    let tmp = tempdir().expect("tempdir");
    let lib = |manifest: &'static str| good_plus(&[("Cargo.toml", manifest), ("src/lib.rs", "")]);
    let bare = make_repo(tmp.path(), &lib("[package]\nname = \"widget\"\n"), "widget");
    let result = state_of(names(&bare));
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("no umbrella prefix"),
        "{}",
        result.detail
    );
    let implicit = make_repo(
        tmp.path(),
        &lib("[package]\nname = \"acme-widget\"\n"),
        "widget2",
    );
    let result = state_of(names(&implicit));
    assert!(result.detail.contains("[lib] name"), "{}", result.detail);
    // `widget2` is the repo name, so `acme-widget` is owner-prefixed and needs `[lib] name`; add it.
    let named = make_repo(
        tmp.path(),
        &lib("[package]\nname = \"acme-widget\"\n[lib]\nname = \"widget\"\n"),
        "widget3",
    );
    assert_eq!(state_of(names(&named)).state, State::Ok);
    // A repo-prefixed library needs no `[lib]` name.
    let repo_prefixed = make_repo(
        tmp.path(),
        &lib("[package]\nname = \"widget4-core\"\n"),
        "widget4",
    );
    assert_eq!(state_of(names(&repo_prefixed)).state, State::Ok);
}

#[test]
fn names_keeps_the_name_of_an_unpublished_library() {
    let tmp = tempdir().expect("tempdir");
    let lib = |manifest: &'static str| good_plus(&[("Cargo.toml", manifest), ("src/lib.rs", "")]);
    let private = make_repo(
        tmp.path(),
        &lib("[package]\nname = \"widget\"\npublish = false\n"),
        "widget",
    );
    let result = state_of(names(&private));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    // `publish.workspace = true` over a workspace that is unpublished counts the same.
    let inherited = make_repo(
        tmp.path(),
        &lib(
            "[workspace.package]\npublish = false\n[package]\nname = \"widget\"\npublish.workspace = true\n",
        ),
        "widget2",
    );
    let result = state_of(names(&inherited));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    // A published bare library still fails.
    let public = make_repo(
        tmp.path(),
        &lib("[package]\nname = \"widget\"\n"),
        "widget3",
    );
    assert_eq!(state_of(names(&public)).state, State::Fail);
}

#[test]
fn names_checks_npm_names_and_skips_private_ones() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[("package.json", "{\"name\": \"ui\", \"bin\": \"cli.js\"}")]);
    let result = state_of(names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Fail);
    assert!(
        result.detail.contains("neither scoped nor prefixed"),
        "{}",
        result.detail
    );
    assert!(
        result.detail.contains("`bin` is a string"),
        "{}",
        result.detail
    );
    let scoped = good_plus(&[(
        "package.json",
        "{\"name\": \"@acme/ui\", \"bin\": {\"ui\": \"cli.js\"}}",
    )]);
    assert_eq!(
        state_of(names(&make_repo(tmp.path(), &scoped, "scoped"))).state,
        State::Ok
    );
    let private = good_plus(&[("package.json", "{\"name\": \"ui\", \"private\": true}")]);
    let result = state_of(names(&make_repo(tmp.path(), &private, "private")));
    assert_eq!(result.state, State::Ok);
    assert!(result.detail.contains("n.a."), "{}", result.detail);
    let broken = good_plus(&[("package.json", "{\"name\": ")]);
    assert_eq!(
        state_of(names(&make_repo(tmp.path(), &broken, "broken"))).state,
        State::Unknown
    );
}

#[test]
fn names_does_not_apply_without_a_published_package() {
    let tmp = tempdir().expect("tempdir");
    let cases: [(&str, &str, &str); 4] = [
        ("no-manifest", "notes.txt", "no package here\n"),
        (
            "virtual-workspace",
            "Cargo.toml",
            "[workspace]\nmembers = []\n",
        ),
        ("nameless-npm", "package.json", "{\"scripts\": {}}"),
        (
            "broken-variant",
            "variants/a/Cargo.toml",
            "[package]\nname = \n",
        ),
    ];
    for (repo_name, path, text) in cases {
        let repo = make_repo(tmp.path(), &good_plus(&[(path, text)]), repo_name);
        let result = state_of(names(&repo));
        assert_eq!(result.state, State::Ok, "{repo_name}: {}", result.detail);
        assert!(result.detail.contains("n.a."), "{}", result.detail);
    }
}

#[test]
fn names_is_unknown_when_a_manifest_cannot_be_read() {
    let tmp = tempdir().expect("tempdir");
    let cases = [
        ("broken-cargo", "Cargo.toml", "[package]\nname = \n"),
        ("broken-npm", "web/package.json", "{\"name\": "),
        ("odd-npm", "package.json", "[]"),
    ];
    for (repo_name, path, text) in cases {
        let repo = make_repo(tmp.path(), &good_plus(&[(path, text)]), repo_name);
        let result = state_of(names(&repo));
        assert_eq!(
            result.state,
            State::Unknown,
            "{repo_name}: {}",
            result.detail
        );
        assert!(result.detail.contains(path), "{}", result.detail);
    }
}

#[test]
fn names_library_prefix_applies_only_in_a_library_repo() {
    let tmp = tempdir().expect("tempdir");
    let core = good_plus(&[
        ("crates/core/Cargo.toml", "[package]\nname = \"core\"\n"),
        ("crates/core/src/lib.rs", ""),
    ]);
    let lib_only = make_repo(tmp.path(), &core, "demo-app");
    assert_eq!(state_of(names(&lib_only)).state, State::Fail);
    let with_bin = good_plus(&[
        ("crates/core/Cargo.toml", "[package]\nname = \"core\"\n"),
        ("crates/core/src/lib.rs", ""),
        (
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\n[[bin]]\nname = \"app\"\n",
        ),
        ("crates/app/src/main.rs", ""),
    ]);
    let repo = make_repo(tmp.path(), &with_bin, "tool");
    let result = state_of(names(&repo));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn names_ignores_variants_binary_when_checking_library_repo() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"widget\"\n"),
        ("src/lib.rs", ""),
        (
            "variants/cli/Cargo.toml",
            "[package]\nname = \"cli\"\n[[bin]]\nname = \"cli\"\n",
        ),
        ("variants/cli/src/main.rs", "fn main() {}\n"),
    ]);
    let repo = make_repo(tmp.path(), &files, "demo-app");
    let result = state_of(names(&repo));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
    assert!(
        result.detail.contains("no umbrella prefix"),
        "{}",
        result.detail
    );
}

#[test]
fn package_names_prefixed_pass() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"evocaslab-ward\"\n"),
        (
            "py/pyproject.toml",
            "[project]\nname = \"Evocaslab_Ward\"\n",
        ),
        ("web/package.json", "{\"name\": \"@evocaslab/ui\"}"),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn package_names_allowed_file_exempts_listed_name_with_reason() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"product\"\n"),
        ("sub/Cargo.toml", "[package]\nname = \"other\"\n"),
        (
            "allowed-names.toml",
            "[[allowed]]\nname = \"product\"\nreason = \"product name\"\n\n[[allowed]]\nname = \"other\"\n",
        ),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Fail);
    assert!(result.detail.contains("name `other`"), "{}", result.detail);
    assert!(
        !result.detail.contains("name `product`"),
        "{}",
        result.detail
    );
}

#[test]
fn package_names_allowed_file_matches_underscores_in_cargo_and_npm() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"my_tool\"\n"),
        ("web/package.json", "{\"name\": \"web_tool\"}"),
        ("py/pyproject.toml", "[project]\nname = \"Py_Tool\"\n"),
        (
            "allowed-names.toml",
            "[[allowed]]\nname = \"my_tool\"\nreason = \"product name\"\n\n\
             [[allowed]]\nname = \"web_tool\"\nreason = \"product name\"\n\n\
             [[allowed]]\nname = \"py-tool\"\nreason = \"product name\"\n",
        ),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);

    let mismatched = good_plus(&[
        ("package.json", "{\"name\": \"other_tool\"}"),
        (
            "allowed-names.toml",
            "[[allowed]]\nname = \"other-tool\"\nreason = \"different name\"\n",
        ),
    ]);
    let result = state_of(package_names(&make_repo(
        tmp.path(),
        &mismatched,
        "other-app",
    )));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
}

#[test]
fn package_names_unprefixed_fail() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[package]\nname = \"ward\"\n"),
        ("pyproject.toml", "[project]\nname = \"evoca-ward\"\n"),
        ("package.json", "{\"name\": \"evocaslab-ui\"}"),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Fail);
    for part in [
        "Cargo.toml name `ward`",
        "pyproject.toml name `evoca-ward`",
        "package.json name `evocaslab-ui` is not @evocaslab/*",
    ] {
        assert!(result.detail.contains(part), "{}", result.detail);
    }
}

#[test]
fn package_names_private_and_workspace_skipped() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
        (
            "a/Cargo.toml",
            "[package]\nname = \"keel\"\npublish = false\n",
        ),
        ("package.json", "{\"name\": \"app\", \"private\": true}"),
        (
            "pyproject.toml",
            "[project]\nname = \"app\"\nclassifiers = [\"Private :: Do Not Upload\"]\n",
        ),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn package_names_inherited_workspace_publish() {
    let tmp = tempdir().expect("tempdir");
    let member = "[package]\nname = \"keel\"\npublish.workspace = true\n";
    let root = "[workspace]\nmembers = [\"a\"]\n";
    let off_root = format!("{root}[workspace.package]\npublish = false\n");
    let off = good_plus(&[("Cargo.toml", off_root.as_str()), ("a/Cargo.toml", member)]);
    assert_eq!(
        state_of(package_names(&make_repo(tmp.path(), &off, "off"))).state,
        State::Ok
    );
    // Inheriting from a workspace that publishes keeps the crate public, so its name is checked.
    let on = good_plus(&[("Cargo.toml", root), ("a/Cargo.toml", member)]);
    assert_eq!(
        state_of(package_names(&make_repo(tmp.path(), &on, "on"))).state,
        State::Fail
    );
}

#[test]
fn package_names_test_fixtures_and_samples_skipped() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("pyproject.toml", "[project]\nname = \"evocaslab-ward\"\n"),
        (
            "tests/fixtures/contracts/pass/pyproject.toml",
            "[project]\nname = \"demo\"\n",
        ),
        ("web/__fixtures__/package.json", "{\"name\": \"demo\"}"),
        (
            "crates/x/testdata/Cargo.toml",
            "[package]\nname = \"demo\"\n",
        ),
        ("samples/app/package.json", "{\"name\": \"app\"}"),
        ("tests/demo/Cargo.toml", "[package]\nname = \"demo\"\n"),
    ]);
    let result = state_of(package_names(&make_repo(tmp.path(), &files, "demo-app")));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
    assert!(
        result.detail.starts_with("1 published manifest(s)"),
        "{}",
        result.detail
    );
    // A folder merely named like a fixture word is not skipped.
    let named = good_plus(&[(
        "fixtures-app/pyproject.toml",
        "[project]\nname = \"demo\"\n",
    )]);
    let result = state_of(package_names(&make_repo(tmp.path(), &named, "named")));
    assert_eq!(result.state, State::Fail);
}

#[test]
fn history_secrets_follows_the_tool_exit_code() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    without_origin(&repo);
    let options = Options::default();
    let tools = tempdir().expect("tempdir");
    let clean = fake_tool(tools.path(), "", 0);
    assert_eq!(
        state_of(history_secrets_with(&repo, &options, &clean)).state,
        State::Ok
    );
    let found = fake_tool(tools.path(), "", 42);
    assert_eq!(
        state_of(history_secrets_with(&repo, &options, &found)).state,
        State::Fail
    );
    let broken = fake_tool(tools.path(), "", 3);
    let result = state_of(history_secrets_with(&repo, &options, &broken));
    assert_eq!(result.state, State::Unknown);
    assert_eq!(result.detail, "gitleaks exited 3");
}

#[test]
fn history_secrets_without_the_tool_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    without_origin(&repo);
    let result = state_of(history_secrets_with(
        &repo,
        &Options::default(),
        &missing_tool(),
    ));
    assert_eq!(result.state, State::Unknown);
    assert_eq!(result.detail, "gitleaks is not installed");
}

/// The real gitleaks (required on CI): a secret deleted from the tip is still in the history.
#[test]
fn history_secret_fails_even_when_deleted_from_tip() {
    if no_gitleaks() {
        return;
    }
    let tmp = tempdir().expect("tempdir");
    let key = format!("AKIA{}", "ABCDEFGHIJKLMNOP");
    let secret = format!(
        "aws_access_key_id = \"{key}\"\naws_secret_access_key = \"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY\"\n"
    );
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[("conf.txt", secret.as_str())]),
        "demo-app",
    );
    git(&repo, &["rm", "-q", "conf.txt"], SAFE_IDENTITY);
    git(&repo, &["commit", "-q", "-m", "drop"], SAFE_IDENTITY);
    without_origin(&repo);
    let options = Options::default();
    let gitleaks = Path::new("gitleaks");
    let result = state_of(history_secrets_with(&repo, &options, gitleaks));
    assert_eq!(result.state, State::Fail, "{}", result.detail);
    let clean = make_repo(tmp.path(), &GOOD, "clean-app");
    without_origin(&clean);
    let result = state_of(history_secrets_with(&clean, &options, gitleaks));
    assert_eq!(result.state, State::Ok, "{}", result.detail);
}

#[test]
fn dossier_without_the_binary_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(
        state_of(dossier_with(&repo, &missing_tool())).state,
        State::Unknown
    );
}

#[test]
fn dossier_reads_json() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let tools = tempdir().expect("tempdir");
    let cases: [(&[&str], State, &str); 6] = [
        (&["ok", "fail", "unknown"], State::Fail, "failed: c1"),
        (&["ok", "unknown"], State::Unknown, "could not tell: c1"),
        (&["ok", "ok"], State::Ok, "2 dossier check(s) ok"),
        // dossier 0.7.0: nothing to check is `n-a`, which is not counted as ok.
        (&["ok", "n-a"], State::Ok, "1 dossier check(s) ok, 1 n-a"),
        (&["n-a"], State::Unknown, "no dossier check ran"),
        (&["ok", "new"], State::Unknown, "could not tell: c1"),
    ];
    for (statuses, expected, detail) in cases {
        let rows: Vec<String> = statuses
            .iter()
            .enumerate()
            .map(|(i, s)| format!("{{\"check\":\"c{i}\",\"status\":\"{s}\",\"message\":\"m\"}}"))
            .collect();
        let json = format!("{{\"schema_version\":1,\"results\":[{}]}}", rows.join(","));
        let tool = fake_tool(tools.path(), &json, 0);
        let result = state_of(dossier_with(&repo, &tool));
        assert_eq!(result.state, expected, "{}", result.detail);
        assert!(result.detail.contains(detail), "{}", result.detail);
    }
}

#[test]
fn dossier_without_json_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let tools = tempdir().expect("tempdir");
    let tool = fake_tool(tools.path(), "not json", 2);
    let result = state_of(dossier_with(&repo, &tool));
    assert_eq!(result.state, State::Unknown);
    assert_eq!(result.detail, "dossier gave no result: no output");
}

#[test]
fn missing_dossier_hint_names_install_not_missing_recipe() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    for result in [
        state_of(dossier_with(&repo, &missing_tool())),
        state_of(readme_current_with(&repo, &missing_tool())),
    ] {
        assert_eq!(result.state, State::Unknown, "{}", result.detail);
        assert!(
            !result.detail.contains("setup-extras"),
            "hint names nonexistent recipe: {}",
            result.detail
        );
        assert!(
            result.detail.contains("install dossier 0.7.0 or later"),
            "{}",
            result.detail
        );
        assert_eq!(
            result.detail.matches("0.7.0").count(),
            1,
            "hint repeats the version: {}",
            result.detail
        );
    }
}

#[test]
fn needs_lists_runtime_tools_gitleaks_and_dossier() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let needs = fs::read_to_string(root.join("needs.yaml")).expect("read needs.yaml");
    let table = fs::read_to_string(root.join("docs/needs.md")).expect("read docs/needs.md");
    for tool in ["gitleaks", "dossier"] {
        assert_eq!(
            needs.matches(&format!("name: {tool}")).count(),
            1,
            "needs.yaml must list {tool} once"
        );
        assert!(
            table
                .lines()
                .any(|line| line.starts_with(&format!("| `{tool}` |")) && line.contains("| run |")),
            "docs/needs.md omits {tool}"
        );
    }
}
