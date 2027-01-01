//! `ommascan-scan`, `public-profile`, `registry-plan`, `github-description`, `github-settings` and `docs-site`,
//! ported from the pytest cases of `public_ready.py`. The network is a fake [`Remote`]; the scanner is a shell
//! script written into the temp folder. Every name, address and path is made up.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use public_ready::State;
use public_ready::checks_remote::{
    Remote, description_problem, docs_site, github_description, github_settings, old_runs,
    ommascan_scan, public_profile, registry_entries, registry_plan,
};
use serde_json::{Value, json};
use tempfile::tempdir;

use crate::common::{GOOD, good_plus, make_repo};

type Statuses = BTreeMap<&'static str, (u16, Option<Value>)>;

/// A fake network: the repo's metadata, a status per sub-path, and the docs site's answers.
#[derive(Debug)]
struct Fake {
    meta: Option<Value>,
    statuses: Statuses,
    /// Status of every page, or of the org page only when `org_up`.
    page_status: u16,
    org_up: bool,
    seen: Mutex<Vec<String>>,
}

impl Fake {
    fn new(meta: Value, statuses: Statuses) -> Self {
        Self {
            meta: Some(meta),
            statuses,
            page_status: 404,
            org_up: false,
            seen: Mutex::new(Vec::new()),
        }
    }

    fn unreadable() -> Self {
        Self {
            meta: None,
            ..Self::new(Value::Null, BTreeMap::new())
        }
    }
}

impl Remote for Fake {
    fn gh_get(&self, path: &str) -> (u16, Option<Value>) {
        if path == "repos/acme/demo-app" {
            return self
                .meta
                .clone()
                .map_or((0, None), |meta| (200, Some(meta)));
        }
        let key = path.strip_prefix("repos/acme/demo-app/").unwrap_or(path);
        self.statuses.get(key).cloned().unwrap_or((404, None))
    }

    fn http_status(&self, url: &str) -> u16 {
        self.seen.lock().expect("lock").push(url.to_owned());
        if self.org_up {
            return if url == "https://docs.evocaslab.com/" {
                200
            } else {
                404
            };
        }
        self.page_status
    }
}

fn enabled() -> Value {
    json!({
        "default_branch": "main",
        "security_and_analysis": {
            "secret_scanning": {"status": "enabled"},
            "secret_scanning_push_protection": {"status": "enabled"},
        },
    })
}

fn pinned() -> (u16, Option<Value>) {
    (
        200,
        Some(json!({"enabled": true, "sha_pinning_required": true})),
    )
}

const FORK_APPROVAL: &str = "actions/permissions/fork-pr-contributor-approval";

fn approval(policy: &str) -> (u16, Option<Value>) {
    (200, Some(json!({"approval_policy": policy})))
}

fn one_ruleset(enforcement: &str, target: &str) -> (u16, Option<Value>) {
    let entry = json!({"id": 1, "enforcement": enforcement, "target": target});
    (200, Some(json!([entry])))
}

fn private_meta() -> Value {
    json!({"default_branch": "main", "private": true, "permissions": {"admin": true}})
}

fn statuses(items: Vec<(&'static str, (u16, Option<Value>))>) -> Statuses {
    items.into_iter().collect()
}

/// `tmp/registry/shared/<file>` with `text`.
fn registry(tmp: &Path, file: &str, text: &str) -> PathBuf {
    let shared = tmp.join("registry").join("shared");
    fs::create_dir_all(&shared).expect("create registry");
    fs::write(shared.join(file), text).expect("write registry");
    tmp.join("registry")
}

fn lab_registry(tmp: &Path, mark: &str) -> PathBuf {
    registry(
        tmp,
        "labs.yaml",
        &format!("repos:\n  - url: https://github.com/acme/demo-app.git\n{mark}"),
    )
}

/// An executable shell script; the scanner stand-in.
fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn rules_dir(tmp: &Path) -> PathBuf {
    let rules = tmp.join("rules");
    fs::create_dir_all(&rules).expect("create rules");
    rules
}

#[test]
fn ommascan_scan_unknown_until_wired() {
    let tmp = tempdir().expect("tempdir");
    let bare = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(ommascan_scan(&bare).expect("runs").state, State::Unknown);
    let flow = "jobs:\n  scan:\n    steps:\n      - run: ommascan scan .\n";
    let wired = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/scan.yml", flow)]),
        "wired",
    );
    let found = ommascan_scan(&wired).expect("runs");
    assert_eq!(found.state, State::Ok);
    assert!(found.detail.contains(".github/workflows/scan.yml:4"));
}

#[test]
fn ommascan_scan_reads_just_modules() {
    let tmp = tempdir().expect("tempdir");
    let recipe = "q-ommascan:\n    ommascan scan static . --preset public\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[("just/quality.just", recipe)]),
        "module",
    );
    let found = ommascan_scan(&repo).expect("runs");
    assert_eq!(found.state, State::Ok);
    assert!(found.detail.contains("just/quality.just:2"));
}

#[test]
fn public_profile_unknown_without_scanner_or_rules() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let none = public_profile(&repo, None, None, None).expect("runs");
    assert_eq!(none.state, State::Unknown);
    let missing_rules = tmp.path().join("no-rules");
    let scanner = tmp.path().join("scanner");
    script(&scanner, "echo '{\"findings\":[]}'");
    let outcome = public_profile(&repo, None, Some(&scanner), Some(&missing_rules)).expect("runs");
    assert_eq!(outcome.state, State::Unknown);
}

#[test]
fn public_profile_reads_findings() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    let scanner = tmp.path().join("scanner");
    script(
        &scanner,
        "echo '{\"findings\":[{\"severity\":\"high\"},{\"severity\":\"low\"}]}'",
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let found = public_profile(&repo, None, Some(&scanner), Some(&rules)).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(
        found.detail.contains("2 finding(s): high 1, low 1"),
        "{}",
        found.detail
    );
    let clean = tmp.path().join("clean-scanner");
    script(&clean, "echo '{\"findings\":[]}'");
    let ok = public_profile(&repo, None, Some(&clean), Some(&rules)).expect("runs");
    assert_eq!(ok.state, State::Ok);
}

#[test]
fn public_profile_accepts_relative_scanner_and_rules_paths() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    assert!(rules.is_dir());
    let scanner = tmp.path().join("scanner");
    script(
        &scanner,
        concat!(
            "while [ \"$#\" -gt 0 ]; do\n",
            "  if [ \"$1\" = \"--rules\" ]; then\n",
            "    case \"$2\" in /*) ;; *) echo 'relative rules' >&2; exit 2;; esac\n",
            "    test -d \"$2\" || { echo 'missing rules' >&2; exit 2; }\n",
            "  fi\n",
            "  shift\n",
            "done\n",
            "echo '{\"findings\":[]}'",
        ),
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .current_dir(tmp.path())
        .args([
            "check",
            repo.to_str().expect("utf-8 path"),
            "--offline",
            "--scanner",
            "./scanner",
            "--rules",
            "./rules",
        ])
        .output()
        .expect("the binary runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("ok      public-profile"),
        "expected public-profile ok, got:\n{text}"
    );
}

#[test]
fn public_profile_accepts_a_relative_registry_folder() {
    let tmp = tempdir().expect("tempdir");
    rules_dir(tmp.path());
    let reg = tmp.path().join("registry");
    fs::create_dir_all(&reg).expect("create registry");
    fs::write(reg.join("security-allow.yaml"), "entries: []\n").expect("write allow list");
    let scanner = tmp.path().join("scanner");
    // The scanner runs inside the checked repo, so the allow list must open from there.
    script(
        &scanner,
        concat!(
            "seen=\n",
            "while [ \"$#\" -gt 0 ]; do\n",
            "  if [ \"$1\" = \"--osv-allow\" ]; then\n",
            "    test -f \"$2\" || { echo 'missing allow list' >&2; exit 2; }\n",
            "    seen=1\n",
            "  fi\n",
            "  shift\n",
            "done\n",
            "test -n \"$seen\" || { echo 'no allow list' >&2; exit 2; }\n",
            "echo '{\"findings\":[]}'",
        ),
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .current_dir(tmp.path())
        .args(["check", repo.to_str().expect("utf-8 path"), "--offline"])
        .args(["--scanner", "./scanner", "--rules", "./rules"])
        .args(["--registry", "./registry"])
        .output()
        .expect("the binary runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("ok      public-profile"),
        "expected public-profile ok, got:\n{text}"
    );
}

#[test]
fn public_profile_accepts_relative_registry_allow_list() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    assert!(rules.is_dir());
    let reg = tmp.path().join("registry");
    fs::create_dir_all(&reg).expect("create registry");
    fs::write(reg.join("security-allow.yaml"), "entries: []\n").expect("write allow list");
    let seen = tmp.path().join("osv_allow.txt");
    let scanner = tmp.path().join("scanner");
    script(
        &scanner,
        &format!(
            concat!(
                "allow=''\n",
                "while [ \"$#\" -gt 0 ]; do\n",
                "  if [ \"$1\" = \"--osv-allow\" ]; then\n",
                "    allow=\"$2\"\n",
                "  fi\n",
                "  shift\n",
                "done\n",
                "printf '%s' \"$allow\" > '{}'\n",
                "test -n \"$allow\" || {{ echo 'missing --osv-allow' >&2; exit 2; }}\n",
                "test -f \"$allow\" || {{ echo \"missing $allow\" >&2; exit 2; }}\n",
                "cat \"$allow\" >/dev/null || {{ echo \"cannot open $allow\" >&2; exit 2; }}\n",
                "echo '{{\"findings\":[]}}'",
            ),
            seen.display()
        ),
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .current_dir(tmp.path())
        .args([
            "check",
            repo.to_str().expect("utf-8 path"),
            "--offline",
            "--registry",
            "./registry",
            "--scanner",
            "./scanner",
            "--rules",
            "./rules",
        ])
        .output()
        .expect("the binary runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("ok      public-profile"),
        "expected public-profile ok, got:\n{text}"
    );
    let recorded = fs::read_to_string(&seen).expect("recorded --osv-allow");
    let recorded_path = Path::new(&recorded);
    assert!(
        recorded_path.is_absolute(),
        "expected absolute path, got {recorded}"
    );
    assert_eq!(
        fs::read_to_string(repo.join(recorded_path)).expect("allow list opens from repo"),
        "entries: []\n"
    );
}

#[test]
fn public_profile_without_json_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    let scanner = tmp.path().join("scanner");
    script(&scanner, "echo 'boom' >&2");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let found = public_profile(&repo, None, Some(&scanner), Some(&rules)).expect("runs");
    assert_eq!(found.state, State::Unknown);
    assert!(found.detail.contains("boom"), "{}", found.detail);
}

#[test]
fn public_profile_passes_the_allow_list() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    let reg = tmp.path().join("registry");
    fs::create_dir_all(&reg).expect("create registry");
    fs::write(reg.join("security-allow.yaml"), "entries: []\n").expect("write allow list");
    let seen = tmp.path().join("args.txt");
    let scanner = tmp.path().join("scanner");
    script(
        &scanner,
        &format!(
            "echo \"$@\" > {}\necho '{{\"findings\":[]}}'",
            seen.display()
        ),
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let found = public_profile(&repo, Some(&reg), Some(&scanner), Some(&rules)).expect("runs");
    assert_eq!(found.state, State::Ok);
    let args = fs::read_to_string(&seen).expect("args file");
    assert!(args.contains("--repo acme/demo-app"), "{args}");
    assert!(args.contains("--osv-allow"), "{args}");
    assert!(args.contains("--preset public"), "{args}");
}

#[test]
fn public_profile_lab_findings_are_expected() {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    let scanner = tmp.path().join("scanner");
    script(&scanner, "echo '{\"findings\":[{\"severity\":\"high\"}]}'");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(
        public_profile(&repo, None, Some(&scanner), Some(&rules))
            .expect("runs")
            .state,
        State::Fail
    );
    let reg = lab_registry(tmp.path(), "    vulnerable-by-design: planted bugs\n");
    let found = public_profile(&repo, Some(&reg), Some(&scanner), Some(&rules)).expect("runs");
    assert_eq!(found.state, State::Ok);
    assert!(
        found.detail.contains("1 expected finding(s)"),
        "{}",
        found.detail
    );
}

fn run_with_findings(findings: &Value) -> public_ready::Outcome {
    let tmp = tempdir().expect("tempdir");
    let rules = rules_dir(tmp.path());
    let payload = tmp.path().join("findings.json");
    let body = json!({ "findings": findings });
    fs::write(&payload, body.to_string()).expect("write findings");
    let scanner = tmp.path().join("scanner");
    script(&scanner, &format!("cat '{}'", payload.display()));
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    public_profile(&repo, None, Some(&scanner), Some(&rules)).expect("runs")
}

#[test]
fn public_profile_names_findings_without_message_or_matched_text() {
    let found = run_with_findings(&json!([
        {
            "severity": "medium",
            "rule_id": "GHSA-xxxx",
            "path": "pnpm-lock.yaml",
            "message": "SECRET_MESSAGE_DO_NOT_PRINT",
            "matched": "SECRET_MATCHED_TEXT",
        },
        {
            "severity": "medium",
            "rule_id": "GHSA-yyyy",
            "path": "pnpm-lock.yaml",
            "message": "ANOTHER_SECRET_VALUE",
        },
    ]));
    assert_eq!(found.state, State::Fail);
    assert_eq!(
        found.detail,
        "2 finding(s): medium 2: GHSA-xxxx (pnpm-lock.yaml), GHSA-yyyy (pnpm-lock.yaml)"
    );
    for hidden in [
        "SECRET_MESSAGE_DO_NOT_PRINT",
        "SECRET_MATCHED_TEXT",
        "ANOTHER_SECRET_VALUE",
    ] {
        assert!(!found.detail.contains(hidden), "{}", found.detail);
    }
}

#[test]
fn public_profile_orders_findings_by_severity_then_id_and_limits_to_five() {
    let found = run_with_findings(&json!([
        {"severity": "low", "rule_id": "r-low", "path": "z.rs"},
        {"severity": "unknown", "rule_id": "r-unk", "path": "u.rs"},
        {"severity": "medium", "rule_id": "r-med-b", "path": "m2.rs"},
        {"severity": "high", "rule_id": "r-high-b", "path": "a.rs"},
        {"severity": "critical", "rule_id": "r-crit", "path": "c.rs"},
        {"severity": "high", "rule_id": "r-high-a", "path": "b.rs"},
        {"severity": "medium", "rule_id": "r-med-a", "path": "m1.rs"},
    ]));
    assert_eq!(found.state, State::Fail);
    assert_eq!(
        found.detail,
        "7 finding(s): critical 1, high 2, low 1, medium 2, unknown 1: \
         r-crit (c.rs), r-high-a (b.rs), r-high-b (a.rs), r-med-a (m1.rs), r-med-b (m2.rs) (+2 more)"
    );
}

#[test]
fn public_profile_shows_question_mark_for_missing_id_or_path_and_strips_control_chars() {
    let found = run_with_findings(&json!([
        {"severity": "high", "path": "src/a\n\x1b[31m\x07b.rs"},
        {"severity": "medium", "rule_id": "rust-rule\r\t"},
        {"severity": "low", "rule_id": "", "path": "\n\t"},
    ]));
    assert_eq!(found.state, State::Fail);
    assert!(
        !found.detail.chars().any(char::is_control),
        "{}",
        found.detail
    );
    assert_eq!(
        found.detail,
        "3 finding(s): high 1, low 1, medium 1: ? (src/a[31mb.rs), rust-rule (?), ? (?)"
    );
}

#[test]
fn registry_parser_reads_scalars_quotes_and_block_text() {
    let tmp = tempdir().expect("tempdir");
    let text = "name: x\nrepos:\n  - url: https://github.com/Acme/One.git # note\n    description: >-\n      first\n      second\n    tags: [rust]\n    extra:\n      nested: 1\n  - url: \"https://github.com/acme/two\"\n    description: 'quoted: yes'\nother:\n  - url: https://github.com/acme/ignored.git\n";
    let reg = registry(tmp.path(), "p.yaml", text);
    let entries = registry_entries(&reg.join("shared")).expect("reads");
    let slugs: Vec<&str> = entries.iter().map(|(slug, _)| slug.as_str()).collect();
    assert_eq!(slugs, ["acme/one", "acme/two"]);
    assert_eq!(
        entries[0].1.get("description").map(String::as_str),
        Some("first second")
    );
    assert_eq!(entries[0].1.get("tags").map(String::as_str), Some("[rust]"));
    assert_eq!(
        entries[1].1.get("description").map(String::as_str),
        Some("quoted: yes")
    );
    let nowhere = registry_entries(&tmp.path().join("nowhere")).expect("reads");
    assert_eq!(nowhere.len(), 0);
}

#[test]
fn registry_parser_keeps_keys_after_a_nested_list() {
    let tmp = tempdir().expect("tempdir");
    let text = "repos:\n  - url: https://github.com/acme/one.git\n    tags:\n      - cli\n      - rust\n    description: A CLI tool.\n    vulnerable-by-design: planted bugs\n  - url: https://github.com/acme/two.git\n    tags:\n    - web\n    description: Second repo.\n";
    let reg = registry(tmp.path(), "p.yaml", text);
    let entries = registry_entries(&reg.join("shared")).expect("reads");
    let slugs: Vec<&str> = entries.iter().map(|(slug, _)| slug.as_str()).collect();
    assert_eq!(slugs, ["acme/one", "acme/two"]);
    assert_eq!(
        entries[0].1.get("description").map(String::as_str),
        Some("A CLI tool.")
    );
    assert_eq!(
        entries[0].1.get("vulnerable-by-design").map(String::as_str),
        Some("planted bugs")
    );
    assert_eq!(
        entries[1].1.get("description").map(String::as_str),
        Some("Second repo.")
    );
}

#[test]
fn registry_plan_checks_entry_description_and_license() {
    let tmp = tempdir().expect("tempdir");
    let reg = registry(
        tmp.path(),
        "p.yaml",
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    description: a demo\n  - url: https://github.com/acme/bare.git\n",
    );
    let good = make_repo(
        tmp.path(),
        &good_plus(&[("Cargo.toml", "[package]\nlicense = \"MIT\"\n")]),
        "demo-app",
    );
    let found = registry_plan(&good, Some(&reg)).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    let bare = make_repo(
        tmp.path(),
        &good_plus(&[("package.json", "{\"name\": \"x\"}")]),
        "bare",
    );
    let found = registry_plan(&bare, Some(&reg)).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("no description"));
    assert!(found.detail.contains("package.json declares no license"));
    let ghost = make_repo(tmp.path(), &GOOD, "ghost");
    assert!(
        registry_plan(&ghost, Some(&reg))
            .expect("runs")
            .detail
            .contains("no entry")
    );
}

#[test]
fn registry_plan_without_a_registry_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    assert_eq!(
        registry_plan(&repo, None).expect("runs").state,
        State::Unknown
    );
}

#[test]
fn registry_plan_matches_the_clone_path_after_a_rename() {
    let tmp = tempdir().expect("tempdir");
    let reg = registry(
        tmp.path(),
        "p.yaml",
        "repos:\n  - url: https://github.com/acme/old-name.git\n    description: d\n",
    );
    let repo = make_repo(tmp.path(), &GOOD, "old-name");
    crate::common::git(
        &repo,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/new-name.git",
        ],
        crate::common::SAFE_IDENTITY,
    );
    assert_eq!(
        registry_plan(&repo, Some(&reg)).expect("runs").state,
        State::Ok
    );
}

#[test]
fn registry_plan_skips_a_workspace_root() {
    let tmp = tempdir().expect("tempdir");
    let reg = registry(
        tmp.path(),
        "p.yaml",
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    description: a demo\n  - url: https://github.com/acme/pkg.git\n    description: a package\n",
    );
    let roots = [
        ("pyproject.toml", "[tool.uv.workspace]\nmembers = []\n"),
        ("Cargo.toml", "[workspace]\nmembers = []\n"),
    ];
    let root = make_repo(tmp.path(), &good_plus(&roots), "demo-app");
    let found = registry_plan(&root, Some(&reg)).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    let package = make_repo(
        tmp.path(),
        &good_plus(&[("pyproject.toml", "[project]\nname = \"pkg\"\n")]),
        "pkg",
    );
    let found = registry_plan(&package, Some(&reg)).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("pyproject.toml declares no license"));
    let capital = make_repo(
        tmp.path(),
        &good_plus(&[("package.json", "{\"name\": \"x\", \"License\": \"MIT\"}")]),
        "cap",
    );
    let detail = registry_plan(&capital, Some(&reg)).expect("runs").detail;
    assert!(detail.contains("declares no license"), "{detail}");
}

fn run_registry_plan(manifest: &str, text: &str) -> public_ready::Outcome {
    let tmp = tempdir().expect("tempdir");
    let reg = registry(
        tmp.path(),
        "p.yaml",
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    description: a demo\n",
    );
    let repo = make_repo(tmp.path(), &good_plus(&[(manifest, text)]), "demo-app");
    registry_plan(&repo, Some(&reg)).expect("runs")
}

#[test]
fn registry_plan_rejects_license_only_in_dependency_or_comment() {
    let npm = run_registry_plan(
        "package.json",
        "{\"name\": \"demo\", \"dependencies\": {\"license-checker\": \"^1.0.0\"}}",
    );
    assert_eq!(npm.state, State::Fail, "{}", npm.detail);
    assert!(
        npm.detail.contains("package.json declares no license"),
        "{}",
        npm.detail
    );

    let cargo = run_registry_plan(
        "Cargo.toml",
        "[package]\nname = \"demo\"\n# license = \"MIT\"\n",
    );
    assert_eq!(cargo.state, State::Fail, "{}", cargo.detail);
    assert!(
        cargo.detail.contains("Cargo.toml declares no license"),
        "{}",
        cargo.detail
    );

    let pyproject = run_registry_plan(
        "pyproject.toml",
        "[project]\nname = \"demo\"\ndependencies = [\"license-checker\"]\n",
    );
    assert_eq!(pyproject.state, State::Fail, "{}", pyproject.detail);
    assert!(
        pyproject
            .detail
            .contains("pyproject.toml declares no license"),
        "{}",
        pyproject.detail
    );
}

#[test]
fn registry_plan_accepts_cargo_license_and_workspace_inheritance() {
    for text in [
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
        "[package]\nname = \"demo\"\nlicense.workspace = true\n",
        "[package]\nname = \"demo\"\nlicense-file = \"LICENSE\"\n",
        "[package]\nname = \"demo\"\nlicense-file.workspace = true\n",
    ] {
        let found = run_registry_plan("Cargo.toml", text);
        assert_eq!(found.state, State::Ok, "{text}: {}", found.detail);
    }
    let disabled = run_registry_plan(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nlicense.workspace = false\n",
    );
    assert_eq!(disabled.state, State::Fail, "{}", disabled.detail);
}

#[test]
fn registry_plan_accepts_package_json_and_pyproject_license_fields() {
    for text in [
        "{\"name\": \"demo\", \"license\": \"MIT\"}",
        "{\"name\": \"demo\", \"licenses\": [{\"type\": \"MIT\"}]}",
    ] {
        let found = run_registry_plan("package.json", text);
        assert_eq!(found.state, State::Ok, "{text}: {}", found.detail);
    }
    for text in [
        "[project]\nname = \"demo\"\nlicense = \"MIT\"\n",
        "[project]\nname = \"demo\"\nlicense = { file = \"LICENSE\" }\n",
        "[project]\nname = \"demo\"\nlicense-files = [\"LICENSE\"]\n",
        "[project]\nname = \"demo\"\nclassifiers = [\"License :: Public Domain\"]\n",
        "[project]\nname = \"demo\"\ndynamic = [\"license\"]\n",
    ] {
        let found = run_registry_plan("pyproject.toml", text);
        assert_eq!(found.state, State::Ok, "{text}: {}", found.detail);
    }
}

#[test]
fn registry_plan_fails_on_unparseable_manifests() {
    for (file, text) in [
        ("package.json", "{ not json"),
        ("Cargo.toml", "[package]\nname = [\n"),
        ("pyproject.toml", "[project]\nname = [\n"),
    ] {
        let found = run_registry_plan(file, text);
        assert_eq!(found.state, State::Fail, "{file}: {}", found.detail);
        assert!(found.detail.contains(file), "{file}: {}", found.detail);
    }
}

#[test]
fn github_settings_all_on() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let fake = Fake::new(
        enabled(),
        statuses(vec![
            ("vulnerability-alerts", (204, None)),
            ("branches/main/protection", (200, Some(json!({})))),
            ("actions/permissions", pinned()),
            (FORK_APPROVAL, approval("all_external_contributors")),
        ]),
    );
    assert_eq!(
        github_settings(&repo, None, &fake).expect("runs").state,
        State::Ok
    );
}

#[test]
fn github_settings_fork_approval_must_cover_every_external_contributor() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let others = |extra: Vec<(&'static str, (u16, Option<Value>))>| {
        let mut all = vec![
            ("vulnerability-alerts", (204, None)),
            ("branches/main/protection", (200, Some(json!({})))),
            ("actions/permissions", pinned()),
        ];
        all.extend(extra);
        Fake::new(enabled(), statuses(all))
    };
    let weak = others(vec![(FORK_APPROVAL, approval("first_time_contributors"))]);
    let found = github_settings(&repo, None, &weak).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("fork approval"), "{}", found.detail);
    let hidden = github_settings(&repo, None, &others(Vec::new())).expect("runs");
    assert_eq!(hidden.state, State::Unknown, "{}", hidden.detail);
}

#[test]
fn github_settings_missing_fail() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let fake = Fake::new(
        enabled(),
        statuses(vec![(
            "actions/permissions",
            (
                200,
                Some(json!({"enabled": true, "sha_pinning_required": false})),
            ),
        )]),
    );
    let found = github_settings(&repo, None, &fake).expect("runs");
    assert_eq!(found.state, State::Fail);
    for word in ["Dependabot alerts", "branch protection", "SHA pinning"] {
        assert!(found.detail.contains(word), "{}", found.detail);
    }
}

fn settings_with_ruleset(enforcement: &str, target: &str) -> public_ready::Outcome {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let fake = Fake::new(
        enabled(),
        statuses(vec![
            ("vulnerability-alerts", (204, None)),
            ("rulesets", one_ruleset(enforcement, target)),
            ("actions/permissions", pinned()),
            (FORK_APPROVAL, approval("all_external_contributors")),
        ]),
    );
    github_settings(&repo, None, &fake).expect("runs")
}

#[test]
fn github_settings_ruleset_counts_as_protection() {
    let found = settings_with_ruleset("active", "branch");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
}

#[test]
fn github_settings_disabled_ruleset_is_no_protection() {
    let found = settings_with_ruleset("disabled", "branch");
    assert_eq!(found.state, State::Fail, "{}", found.detail);
    assert!(
        found.detail.contains("branch protection or ruleset"),
        "{}",
        found.detail
    );
}

#[test]
fn github_settings_evaluate_ruleset_is_no_protection() {
    let found = settings_with_ruleset("evaluate", "branch");
    assert_eq!(found.state, State::Fail, "{}", found.detail);
    assert!(
        found.detail.contains("branch protection or ruleset"),
        "{}",
        found.detail
    );
}

#[test]
fn github_settings_tag_ruleset_is_no_protection() {
    let found = settings_with_ruleset("active", "tag");
    assert_eq!(found.state, State::Fail, "{}", found.detail);
    assert!(
        found.detail.contains("branch protection or ruleset"),
        "{}",
        found.detail
    );
}

#[test]
fn a_lab_may_have_dependabot_alerts_off_but_nothing_else() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let reg = lab_registry(
        tmp.path(),
        "    vulnerable-by-design: planted bugs for benchmarks\n",
    );
    let fake = Fake::new(
        enabled(),
        statuses(vec![
            ("branches/main/protection", (200, Some(json!({})))),
            ("actions/permissions", pinned()),
            (FORK_APPROVAL, approval("all_external_contributors")),
        ]),
    );
    assert_eq!(
        github_settings(&repo, Some(&reg), &fake)
            .expect("runs")
            .state,
        State::Ok
    );
    let open = Fake::new(
        enabled(),
        statuses(vec![
            ("branches/main/protection", (200, Some(json!({})))),
            ("actions/permissions", (200, Some(json!({"enabled": true})))),
        ]),
    );
    let found = github_settings(&repo, Some(&reg), &open).expect("runs");
    assert!(found.detail.contains("SHA pinning"), "{}", found.detail);
}

#[test]
fn an_unmarked_repo_still_needs_dependabot_alerts() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let reg = lab_registry(tmp.path(), "    tags: [rust]\n");
    let fake = Fake::new(
        enabled(),
        statuses(vec![
            ("branches/main/protection", (200, Some(json!({})))),
            ("actions/permissions", pinned()),
        ]),
    );
    let found = github_settings(&repo, Some(&reg), &fake).expect("runs");
    assert!(
        found.detail.contains("Dependabot alerts"),
        "{}",
        found.detail
    );
}

#[test]
fn github_settings_unreadable_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let down = Fake::unreadable();
    assert_eq!(
        github_settings(&repo, None, &down).expect("runs").state,
        State::Unknown
    );
    let hidden = Fake::new(json!({"default_branch": "main"}), BTreeMap::new());
    assert_eq!(
        github_settings(&repo, None, &hidden).expect("runs").state,
        State::Unknown
    );
}

#[test]
fn github_settings_unread_alerts_protection_or_rulesets_are_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    for status in [403, 0] {
        let fake = Fake::new(
            enabled(),
            statuses(vec![
                ("vulnerability-alerts", (status, None)),
                ("branches/main/protection", (200, Some(json!({})))),
                ("actions/permissions", pinned()),
                (FORK_APPROVAL, approval("all_external_contributors")),
            ]),
        );
        let found = github_settings(&repo, None, &fake).expect("runs");
        assert_eq!(found.state, State::Unknown, "{status}: {}", found.detail);
        assert!(
            found.detail.contains("Dependabot alerts"),
            "{}",
            found.detail
        );
    }

    for (protection, rulesets, expected) in [
        ((403, None), (403, None), "branch protection"),
        ((0, None), (0, None), "branch protection"),
        ((404, None), (403, None), "rulesets"),
        ((403, None), (200, Some(json!([]))), "branch protection"),
    ] {
        let fake = Fake::new(
            enabled(),
            statuses(vec![
                ("vulnerability-alerts", (204, None)),
                ("branches/main/protection", protection),
                ("rulesets", rulesets),
                ("actions/permissions", pinned()),
                (FORK_APPROVAL, approval("all_external_contributors")),
            ]),
        );
        let found = github_settings(&repo, None, &fake).expect("runs");
        assert_eq!(found.state, State::Unknown, "{}", found.detail);
        assert!(found.detail.contains(expected), "{}", found.detail);
    }

    // A setting that is really off still wins over an unreadable one.
    let off_and_unread = Fake::new(
        enabled(),
        statuses(vec![
            ("vulnerability-alerts", (404, None)),
            ("branches/main/protection", (403, None)),
            ("rulesets", (403, None)),
            ("actions/permissions", pinned()),
            (FORK_APPROVAL, approval("all_external_contributors")),
        ]),
    );
    let found = github_settings(&repo, None, &off_and_unread).expect("runs");
    assert_eq!(found.state, State::Fail, "{}", found.detail);
    assert!(
        found.detail.contains("Dependabot alerts"),
        "{}",
        found.detail
    );
    assert!(
        found.detail.contains("branch protection"),
        "{}",
        found.detail
    );
}

#[test]
fn github_settings_private_checks_what_it_can_carry() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let on = Fake::new(
        private_meta(),
        statuses(vec![
            ("vulnerability-alerts", (204, None)),
            ("actions/permissions", pinned()),
        ]),
    );
    let found = github_settings(&repo, None, &on).expect("runs");
    assert_eq!(found.state, State::Ok);
    assert!(found.detail.contains("switch"));
    let off = Fake::new(
        private_meta(),
        statuses(vec![
            ("vulnerability-alerts", (404, None)),
            ("actions/permissions", (200, Some(json!({"enabled": true})))),
        ]),
    );
    let found = github_settings(&repo, None, &off).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("Dependabot alerts"));
    assert!(found.detail.contains("SHA pinning"));
}

#[test]
fn github_settings_private_without_admin_or_unreadable_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let no_admin =
        json!({"default_branch": "main", "private": true, "permissions": {"admin": false}});
    let on = statuses(vec![
        ("vulnerability-alerts", (204, None)),
        ("actions/permissions", pinned()),
    ]);
    let fake = Fake::new(no_admin, on);
    assert_eq!(
        github_settings(&repo, None, &fake).expect("runs").state,
        State::Unknown
    );
    let partial = Fake::new(
        private_meta(),
        statuses(vec![("vulnerability-alerts", (204, None))]),
    );
    assert_eq!(
        github_settings(&repo, None, &partial).expect("runs").state,
        State::Unknown
    );
}

#[test]
fn description_problems() {
    let cases: [(&str, &str, Option<&str>); 10] = [
        ("", "", Some("empty")),
        ("   ", "", Some("empty")),
        ("Shared internal library: auth", "", Some("generic")),
        ("demo-app", "", Some("generic")),
        ("Demo App", "", Some("generic")),
        ("TODO", "", Some("generic")),
        ("Different notes", "", Some("too short")),
        (
            "Rust login building blocks for web apps.",
            "Another sentence here.",
            Some("differs"),
        ),
        ("Rust login building blocks for web apps.", "", None),
        (
            "Rust login  building blocks for web apps.",
            "Rust login building blocks for web apps.",
            None,
        ),
    ];
    for (text, reg, expected) in cases {
        let found = description_problem(text, "demo-app", reg).expect("runs");
        match expected {
            None => assert_eq!(found, None, "{text:?}"),
            Some(start) => assert!(
                found
                    .as_deref()
                    .is_some_and(|problem| problem.starts_with(start)),
                "{text:?}: {found:?}"
            ),
        }
    }
}

#[test]
fn github_description_reads_github_and_registry() {
    let tmp = tempdir().expect("tempdir");
    let reg = registry(
        tmp.path(),
        "p.yaml",
        "repos:\n  - url: https://github.com/acme/demo-app.git\n    description: A demo app for tests.\n",
    );
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let same = Fake::new(
        json!({"description": "A demo app for tests."}),
        BTreeMap::new(),
    );
    assert_eq!(
        github_description(&repo, Some(&reg), &same)
            .expect("runs")
            .state,
        State::Ok
    );
    let generic = Fake::new(
        json!({"description": "Shared internal library: demo-app"}),
        BTreeMap::new(),
    );
    let found = github_description(&repo, Some(&reg), &generic).expect("runs");
    assert_eq!(found.state, State::Fail);
    assert!(found.detail.contains("gh repo edit acme/demo-app"));
    let null = Fake::new(json!({"description": null}), BTreeMap::new());
    assert_eq!(
        github_description(&repo, Some(&reg), &null)
            .expect("runs")
            .state,
        State::Fail
    );
    let down = Fake::unreadable();
    assert_eq!(
        github_description(&repo, Some(&reg), &down)
            .expect("runs")
            .state,
        State::Unknown
    );
}

const PAGES_DRAFT: &str =
    "jobs:\n  deploy:\n    steps:\n      - uses: actions/deploy-pages@0123abcd # v5\n";

#[test]
fn docs_site_ok_on_200() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let mut fake = Fake::unreadable();
    fake.page_status = 200;
    let found = docs_site(&repo, &fake).expect("runs");
    assert_eq!(found.state, State::Ok);
    let seen = fake.seen.lock().expect("lock").clone();
    assert_eq!(seen, ["https://docs.evocaslab.com/demo-app/"]);
}

#[test]
fn docs_site_never_fails_when_the_org_site_is_down() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    for status in [0, 404, 301, 500] {
        let mut fake = Fake::unreadable();
        fake.page_status = status;
        let found = docs_site(&repo, &fake).expect("runs");
        assert_eq!(found.state, State::Unknown, "{status}");
        assert!(found.detail.contains("docs.evocaslab.com/demo-app/"));
    }
}

#[test]
fn docs_site_private_with_a_pages_workflow_is_ok() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflow-drafts/pages.yml", PAGES_DRAFT)]),
        "demo-app",
    );
    let mut fake = Fake::new(private_meta(), BTreeMap::new());
    fake.org_up = true;
    let found = docs_site(&repo, &fake).expect("runs");
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    assert!(found.detail.contains(".github/workflow-drafts/pages.yml"));
}

#[test]
fn docs_site_private_without_a_pages_workflow_fails() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    let mut fake = Fake::new(private_meta(), BTreeMap::new());
    fake.org_up = true;
    assert_eq!(docs_site(&repo, &fake).expect("runs").state, State::Fail);
}

#[test]
fn docs_site_public_not_answering_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/pages.yml", PAGES_DRAFT)]),
        "demo-app",
    );
    let public =
        json!({"default_branch": "main", "private": false, "permissions": {"admin": true}});
    let mut fake = Fake::new(public, BTreeMap::new());
    fake.org_up = true;
    assert_eq!(docs_site(&repo, &fake).expect("runs").state, State::Unknown);
}

#[test]
fn docs_site_with_unread_metadata_is_unknown_and_says_why() {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[(".github/workflows/pages.yml", PAGES_DRAFT)]),
        "demo-app",
    );
    let mut fake = Fake::unreadable();
    fake.org_up = true;
    let found = docs_site(&repo, &fake).expect("runs");
    assert_eq!(found.state, State::Unknown);
    assert!(found.detail.contains("not readable"), "{}", found.detail);
    assert!(!found.detail.contains("no site yet"), "{}", found.detail);
}

#[test]
fn ommascan_scan_still_sees_the_old_name() {
    let tmp = tempdir().expect("tempdir");
    let recipe = "q-bulwark:\n    bulwark scan static . --preset public\n";
    let repo = make_repo(
        tmp.path(),
        &good_plus(&[("just/quality.just", recipe)]),
        "old-name",
    );
    let found = ommascan_scan(&repo).expect("runs");
    assert_eq!(found.state, State::Ok);
}

const RUNS: &str = "actions/runs?per_page=100&page=1";
const JOBS: &str = "actions/runs/7/jobs?filter=all&per_page=100";

fn list(key: &str, total: u64, items: &Value) -> (u16, Option<Value>) {
    (200, Some(json!({"total_count": total, key: items})))
}

/// `old-runs` of a private repo whose network answers `items`.
fn old_runs_of(items: Vec<(&'static str, (u16, Option<Value>))>) -> public_ready::Outcome {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    old_runs(&repo, &Fake::new(private_meta(), statuses(items))).expect("runs")
}

#[test]
fn old_runs_on_a_self_hosted_runner_fail_without_naming_it() {
    for job in [
        json!({"runner_group_name": "Default", "runner_name": "box-one", "labels": ["linux"]}),
        json!({"runner_group_name": null, "labels": ["self-hosted"]}),
    ] {
        let found = old_runs_of(vec![
            (RUNS, list("workflow_runs", 1, &json!([{"id": 7}]))),
            (JOBS, list("jobs", 1, &json!([job]))),
        ]);
        assert_eq!(found.state, State::Fail);
        assert!(found.detail.starts_with("1 run(s)"), "{}", found.detail);
        assert!(found.detail.ends_with(": 7"), "{}", found.detail);
        assert!(!found.detail.contains("box-one"), "{}", found.detail);
    }
}

#[test]
fn old_runs_that_are_hosted_or_absent_pass() {
    let hosted = json!([
        {"runner_group_name": "GitHub Actions", "labels": ["ubuntu-latest"]},
        {"runner_group_name": "", "labels": ["ubuntu-latest"]},
    ]);
    let found = old_runs_of(vec![
        (RUNS, list("workflow_runs", 1, &json!([{"id": 7}]))),
        (JOBS, list("jobs", 2, &hosted)),
    ]);
    assert_eq!(found.state, State::Ok, "{}", found.detail);
    let none = old_runs_of(vec![(RUNS, list("workflow_runs", 0, &json!([])))]);
    assert_eq!(none.state, State::Ok, "{}", none.detail);
}

#[test]
fn old_runs_that_are_not_all_read_are_unknown() {
    let one = || (RUNS, list("workflow_runs", 1, &json!([{"id": 7}])));
    for items in [
        vec![(RUNS, (403, None))],
        vec![one()],
        vec![one(), (JOBS, list("jobs", 2, &json!([])))],
        vec![(RUNS, list("workflow_runs", 2, &json!([])))],
    ] {
        let found = old_runs_of(items);
        assert_eq!(found.state, State::Unknown, "{}", found.detail);
    }
}
