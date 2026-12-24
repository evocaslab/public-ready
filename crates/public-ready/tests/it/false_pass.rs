//! Cases where a check once said `ok` for something it did not look at, run through the binary. Every name, address
//! and path is made up.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use crate::common::{
    FIXTURE_PRIVATE_NAME, GOOD, SAFE_IDENTITY, git, good_plus, home_path, make_repo,
};

/// The domain of the personal address the fixtures leak.
const DOMAIN: &str = "corp-post.io";

fn address() -> String {
    format!("boss{}{DOMAIN}", "@")
}

fn commit(repo: &Path, message: &str) {
    git(repo, &["add", "-A"], SAFE_IDENTITY);
    git(repo, &["commit", "-q", "-m", message], SAFE_IDENTITY);
}

/// A repo with no origin, so nothing is left unread for want of a network.
fn local_repo(tmp: &Path, files: &[(&str, &str)], name: &str) -> std::path::PathBuf {
    let repo = make_repo(tmp, files, name);
    git(&repo, &["remote", "remove", "origin"], SAFE_IDENTITY);
    repo
}

/// The output of `check --offline` with a names list that holds `names`.
fn check(tmp: &Path, repo: &Path, names: &str) -> String {
    let list = tmp.join("names.txt");
    fs::write(&list, names).expect("write the names list");
    let out = Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .arg("check")
        .arg(repo)
        .arg("--offline")
        .arg("--private-names")
        .arg(&list)
        .output()
        .expect("the binary runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The line of check `id`.
fn line<'a>(text: &'a str, id: &str) -> &'a str {
    text.lines()
        .find(|line| line.split_whitespace().nth(1) == Some(id))
        .unwrap_or_else(|| panic!("no {id} line in {text}"))
}

fn assert_state(text: &str, id: &str, state: &str) {
    assert!(line(text, id).starts_with(state), "wanted {state}: {text}");
}

fn assert_nothing_repeated(text: &str) {
    assert!(!text.contains(DOMAIN), "{text}");
    assert!(!text.contains("widget-internal"), "{text}");
}

#[test]
fn a_clean_repo_with_a_names_list_passes_both() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "ok");
    assert_state(&text, "emails", "ok");
    assert_state(&text, "self-hosted", "ok");
}

#[test]
fn an_empty_names_list_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let text = check(tmp.path(), &repo, "# only a comment\n");
    assert_state(&text, "private-paths", "unknown");
}

#[test]
fn what_was_added_and_removed_is_still_found() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let note = format!("{}\n{}\n{FIXTURE_PRIVATE_NAME}\n", home_path(), address());
    fs::write(repo.join("notes.txt"), note).expect("write");
    commit(&repo, "add notes");
    fs::remove_file(repo.join("notes.txt")).expect("remove");
    commit(&repo, "remove notes");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "fail");
    assert!(
        line(&text, "private-paths").contains("notes.txt (home path)"),
        "{text}"
    );
    assert!(
        line(&text, "private-paths").contains("notes.txt (private repo name)"),
        "{text}"
    );
    assert_state(&text, "emails", "fail");
    assert!(
        line(&text, "emails").contains("notes.txt (personal address)"),
        "{text}"
    );
    assert_nothing_repeated(&text);
}

#[test]
fn a_commit_message_is_read() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let message = format!(
        "run in {} as {FIXTURE_PRIVATE_NAME}, ask {}.",
        home_path(),
        address()
    );
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", &message],
        SAFE_IDENTITY,
    );
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "fail");
    assert_state(&text, "emails", "fail");
    assert!(
        line(&text, "emails").contains("message (personal address)"),
        "{text}"
    );
    assert_nothing_repeated(&text);
}

#[test]
fn a_tag_message_and_a_tagger_are_read() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let message = format!("for {FIXTURE_PRIVATE_NAME}");
    git(&repo, &["tag", "-a", "v1", "-m", &message], &address());
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "fail");
    assert_state(&text, "emails", "fail");
    assert!(
        line(&text, "emails").contains("tagger (personal address)"),
        "{text}"
    );
    assert_nothing_repeated(&text);
}

#[test]
fn a_utf16_file_is_read() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let note = format!("{} {}\n", address(), home_path());
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(note.encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(repo.join("u.txt"), bytes).expect("write");
    commit(&repo, "add");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "fail");
    assert_state(&text, "emails", "fail");
}

#[test]
fn random_bytes_of_a_picture_are_no_address_but_its_text_is_read() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let noise = format!("\u{1}\u{2}\0abcde{}x.yz\0\u{3}\u{4}", "@");
    fs::write(repo.join("shot.png"), noise).expect("write");
    commit(&repo, "add");
    assert_state(
        &check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME),
        "emails",
        "ok",
    );

    fs::write(
        repo.join("shot.png"),
        format!("\u{1}\0Author {}\0\u{3}", address()),
    )
    .expect("write");
    commit(&repo, "change");
    assert_state(
        &check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME),
        "emails",
        "fail",
    );
}

#[test]
fn a_file_that_only_looks_like_a_lock_file_is_read() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("# {}\n", address());
    let repo = local_repo(tmp.path(), &good_plus(&[("clock.py", &note)]), "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "emails", "fail");
}

#[test]
fn a_file_too_large_to_read_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let large = "padding padding\n".repeat(700_000);
    let repo = local_repo(tmp.path(), &good_plus(&[("big.txt", &large)]), "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "unknown");
    assert_state(&text, "emails", "unknown");
    assert!(line(&text, "emails").contains("big.txt"), "{text}");
}

#[test]
fn a_shallow_clone_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let source = local_repo(tmp.path(), &GOOD, "demo-app");
    git(
        &source,
        &["commit", "-q", "--allow-empty", "-m", "two"],
        SAFE_IDENTITY,
    );
    let url = format!("file://{}", source.to_str().expect("utf-8 path"));
    let shallow = tmp.path().join("shallow");
    let target = shallow.to_str().expect("utf-8 path");
    git(
        &source,
        &["clone", "-q", "--depth", "1", &url, target],
        SAFE_IDENTITY,
    );
    git(&shallow, &["remote", "remove", "origin"], SAFE_IDENTITY);
    let text = check(tmp.path(), &shallow, FIXTURE_PRIVATE_NAME);
    for id in ["private-paths", "emails", "client-names", "history-secrets"] {
        assert_state(&text, id, "unknown");
    }
}

#[test]
fn a_runner_that_is_not_githubs_is_never_ok() {
    let cases = [
        ("    runs-on: [linux, x64, gpu-box]\n", "fail"),
        ("    runs-on: gpu-box\n", "fail"),
        ("    runs-on:\n      - gpu-box\n", "fail"),
        ("    runs-on: {group: our-runners}\n", "unknown"),
        ("    runs-on:\n      group: our-runners\n", "unknown"),
        ("    runs-on: ${{ inputs.runner }}\n", "unknown"),
        (
            "    strategy:\n      matrix:\n        os: [ubuntu-latest, gpu-box]\n    runs-on: ${{ matrix.os }}\n",
            "fail",
        ),
        (
            "    strategy:\n      matrix:\n        os: [ubuntu-24.04, macos-15-intel]\n        include:\n          - os: windows-11-arm\n    runs-on: ${{ matrix.os }}\n",
            "ok",
        ),
        (
            "    uses: other-org/shared/.github/workflows/build.yml@v1\n",
            "unknown",
        ),
        ("    uses: ./.github/workflows/build.yml\n", "ok"),
        ("    uses: $/.github/workflows/build.yml\n", "ok"),
    ];
    for (job, state) in cases {
        let tmp = tempdir().expect("tempdir");
        let flow = format!("on: push\njobs:\n  a:\n{job}    steps: []\n");
        let files = good_plus(&[(".github/workflows/ci.yml", flow.as_str())]);
        let repo = local_repo(tmp.path(), &files, "demo-app");
        let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
        assert_state(&text, "self-hosted", state);
    }
}

#[test]
fn an_instruction_file_is_read_whatever_its_size_or_encoding() {
    let host = "host 192.168.1.5\n";
    let large = format!("{}{host}", "padding padding\n".repeat(100_000));
    let mut latin = vec![b'c', b'a', b'f', 0xE9, b'\n'];
    latin.extend(host.bytes());
    let cases = [
        (large.into_bytes(), "fail"),
        (latin, "fail"),
        ("padding padding\n".repeat(700_000).into_bytes(), "unknown"),
    ];
    for (bytes, state) in cases {
        let tmp = tempdir().expect("tempdir");
        let repo = local_repo(tmp.path(), &GOOD, "demo-app");
        fs::write(repo.join("AGENTS.md"), bytes).expect("write");
        commit(&repo, "add rules");
        let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
        assert_state(&text, "agents-disclosure", state);
    }
}

#[test]
fn a_windows_path_with_a_placeholder_is_no_home_path() {
    let tmp = tempdir().expect("tempdir");
    let note = format!("Put it in C:{0}Users{0}<you>{0}bin\n", '\\');
    let repo = local_repo(tmp.path(), &good_plus(&[("note.txt", &note)]), "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "private-paths", "ok");
}

#[test]
fn a_file_name_with_an_at_sign_is_no_address() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("logo@dark.png", "picture\n"),
        ("getty@tty1.service", "[Unit]\n"),
    ]);
    let repo = local_repo(tmp.path(), &files, "demo-app");
    assert_state(
        &check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME),
        "emails",
        "ok",
    );

    let named = format!("{}.png", address());
    fs::write(repo.join(named), "picture\n").expect("write");
    commit(&repo, "add");
    assert_state(
        &check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME),
        "emails",
        "fail",
    );
}

#[test]
fn neighbouring_fields_of_a_binary_file_are_not_joined() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let gap = "\0".repeat(40);
    let record = format!("{gap}{}{gap}-1{gap}", address());
    fs::write(repo.join("table.bin"), record).expect("write");
    commit(&repo, "add");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "emails", "fail");
}

#[test]
fn an_ok_names_the_compressed_files_it_did_not_unpack() {
    let tmp = tempdir().expect("tempdir");
    let repo = local_repo(tmp.path(), &GOOD, "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert!(!line(&text, "emails").contains("compressed"), "{text}");

    fs::write(repo.join("data.zip"), "PK").expect("write");
    commit(&repo, "add");
    fs::remove_file(repo.join("data.zip")).expect("remove");
    commit(&repo, "remove");
    fs::write(repo.join("pack.tar.gz"), "gz").expect("write");
    commit(&repo, "add");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    for id in ["private-paths", "emails", "client-names"] {
        let found = line(&text, id);
        if found.starts_with("ok") {
            assert!(
                found.contains("2 compressed file(s) not unpacked"),
                "{text}"
            );
        }
    }
    assert_state(&text, "private-paths", "ok");
    assert_state(&text, "emails", "ok");
}

#[test]
fn an_allowed_name_is_not_counted_as_prefixed() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[
        ("pyproject.toml", "[project]\nname = \"demo\"\n"),
        (
            "allowed-names.toml",
            "[[allowed]]\nname = \"demo\"\nreason = \"product name\"\n",
        ),
    ]);
    let repo = local_repo(tmp.path(), &files, "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    let found = line(&text, "package-names");
    assert!(
        found.contains("0 published manifest(s) prefixed, 1 not prefixed but allowed"),
        "{text}"
    );
}

#[test]
fn a_manifest_that_does_not_parse_is_unknown() {
    let tmp = tempdir().expect("tempdir");
    let files = good_plus(&[("package.json", "{ not json")]);
    let repo = local_repo(tmp.path(), &files, "demo-app");
    let text = check(tmp.path(), &repo, FIXTURE_PRIVATE_NAME);
    assert_state(&text, "package-names", "unknown");
}
