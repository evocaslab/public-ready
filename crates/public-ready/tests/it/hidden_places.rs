//! Places a key or a name can sit in where a plain scan of the patches does not look, and the list of accepted
//! findings. Run through the binary; every key and name is made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::{TempDir, tempdir};

use crate::common::{GOOD, SAFE_IDENTITY, git, make_repo, without_origin};

const CLIENT: &str = "zorg portal";

fn key() -> String {
    format!("AKIA{}", "ABCDEFGHIJKLMNOP")
}

fn no_gitleaks() -> bool {
    Command::new("gitleaks").arg("version").output().is_err()
}

fn repo() -> (TempDir, PathBuf) {
    let tmp = tempdir().expect("tempdir");
    let repo = make_repo(tmp.path(), &GOOD, "demo-app");
    without_origin(&repo);
    (tmp, repo)
}

fn commit(repo: &Path) {
    git(repo, &["add", "-A", "-f"], SAFE_IDENTITY);
    git(repo, &["commit", "-q", "-m", "change"], SAFE_IDENTITY);
}

fn with_file(name: &str, bytes: &[u8]) -> (TempDir, PathBuf) {
    let (tmp, repo) = repo();
    fs::write(repo.join(name), bytes).expect("write");
    commit(&repo);
    (tmp, repo)
}

fn answer(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Everything `check` prints, with a client list and the `extra` flags.
fn check(tmp: &Path, repo: &Path, extra: &[&str]) -> String {
    let names = tmp.join("names.txt");
    fs::write(&names, CLIENT).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_public-ready"))
        .arg("check")
        .arg(repo)
        .arg("--client-names")
        .arg(&names)
        .arg("--private-names")
        .arg(&names)
        .args(extra)
        .output()
        .expect("the binary runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(!text.contains(&key()), "the key is repeated: {text}");
    format!("{text}{}", String::from_utf8_lossy(&out.stderr))
}

fn line<'a>(text: &'a str, id: &str) -> &'a str {
    text.lines()
        .find(|line| line.split_whitespace().nth(1) == Some(id))
        .unwrap_or_else(|| panic!("no {id} line in {text}"))
}

#[track_caller]
fn assert_state(tmp: &Path, repo: &Path, id: &str, state: &str) -> String {
    let text = check(tmp, repo, &["--offline"]);
    let found = line(&text, id).to_owned();
    assert!(found.starts_with(state), "wanted {state}: {found}");
    found
}

#[track_caller]
fn assert_secret(tmp: &Path, repo: &Path) -> String {
    assert_state(tmp, repo, "history-secrets", "fail")
}

#[test]
fn a_key_in_a_file_with_a_nul_byte_fails() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file("a.bin", format!("x\0\ntoken = {}\n", key()).as_bytes());
    let found = assert_secret(tmp.path(), &repo);
    assert!(found.contains("a.bin"), "{found}");
}

#[test]
fn a_key_in_a_utf16_file_fails() {
    if no_gitleaks() {
        return;
    }
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(
        format!("token = {}\n", key())
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    let (tmp, repo) = with_file("a.txt", &bytes);
    assert_secret(tmp.path(), &repo);
}

#[test]
fn a_key_in_a_lock_file_fails_and_a_checksum_does_not() {
    if no_gitleaks() {
        return;
    }
    let hash =
        "q0Zz9wXv7Lk3Jh5Gf1Ds8Ap2Oi4Uy6Tr0Ew9Qm7Nb5Vc3Xz1Lk8Jh6Gf4Ds2Aq0Zz9wXv7Lk3Jh5Gf1Ds8Ap==";
    let clean =
        format!("\"js-token\": {{\"integrity\": \"sha512-{hash}\"}}\ntoken=sha512-{hash}\n");
    let (tmp, repo) = with_file("package-lock.json", clean.as_bytes());
    assert_state(tmp.path(), &repo, "history-secrets", "ok");
    fs::write(
        repo.join("package-lock.json"),
        format!("{clean}\"resolved\": \"https://x/?k={}\"\n", key()),
    )
    .expect("write");
    commit(&repo);
    assert_secret(tmp.path(), &repo);
}

#[test]
fn a_key_added_only_by_a_merge_commit_fails() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = repo();
    let main = answer(&repo, &["symbolic-ref", "--short", "HEAD"]);
    git(&repo, &["checkout", "-q", "-b", "side"], SAFE_IDENTITY);
    fs::write(repo.join("side.txt"), "side\n").expect("write");
    commit(&repo);
    git(&repo, &["checkout", "-q", &main], SAFE_IDENTITY);
    git(
        &repo,
        &["merge", "-q", "--no-ff", "--no-commit", "side"],
        SAFE_IDENTITY,
    );
    fs::write(repo.join("evil.txt"), key()).expect("write");
    commit(&repo);
    let found = assert_secret(tmp.path(), &repo);
    assert!(found.contains("evil.txt"), "{found}");
}

#[test]
fn a_key_in_a_tagged_blob_fails() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = repo();
    fs::write(tmp.path().join("loose"), key()).expect("write");
    let loose = tmp.path().join("loose");
    let loose = loose.to_str().expect("utf-8 path");
    let blob = answer(&repo, &["hash-object", "-w", loose]);
    git(&repo, &["tag", "data", &blob], SAFE_IDENTITY);
    assert_secret(tmp.path(), &repo);
}

#[test]
fn a_key_as_a_file_branch_or_author_name_fails_and_is_not_repeated() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file(&format!("{}.txt", key()), b"x\n");
    assert_secret(tmp.path(), &repo);

    let (tmp, branch) = self::repo();
    git(&branch, &["branch", &key()], SAFE_IDENTITY);
    assert_secret(tmp.path(), &branch);

    let (tmp, author) = self::repo();
    let who = format!("--author={} <{SAFE_IDENTITY}>", key());
    git(
        &author,
        &["commit", "-q", "--allow-empty", "-m", "x", &who],
        SAFE_IDENTITY,
    );
    assert_secret(tmp.path(), &author);
}

#[test]
fn a_file_name_that_is_a_key_is_not_repeated_by_a_finding_in_the_file() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file(&format!("{}.txt", key()), key().as_bytes());
    assert_secret(tmp.path(), &repo);
}

#[test]
fn compressed_content_is_unknown_whatever_its_name() {
    for (name, bytes) in [
        ("a.zip", &b"PK\x03\x04rest"[..]),
        ("a.dat", b"PK\x03\x04rest"),
        ("b", b"\x1f\x8b\x08rest"),
        ("c.txt", b"%PDF-1.7\n"),
        (
            "big.bin",
            b"version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 1\n",
        ),
    ] {
        let (tmp, repo) = with_file(name, bytes);
        let found = assert_state(tmp.path(), &repo, "client-names", "unknown");
        assert!(found.contains(name), "{found}");
        assert_state(tmp.path(), &repo, "private-paths", "unknown");
        assert_state(tmp.path(), &repo, "emails", "unknown");
        if !no_gitleaks() {
            assert_state(tmp.path(), &repo, "history-secrets", "unknown");
        }
    }
}

#[test]
fn a_graft_does_not_hide_older_commits() {
    let (tmp, repo) = with_file("old.txt", format!("{} {CLIENT}\n", key()).as_bytes());
    fs::remove_file(repo.join("old.txt")).expect("remove");
    commit(&repo);
    let head = answer(&repo, &["rev-parse", "HEAD"]);
    fs::create_dir_all(repo.join(".git/info")).expect("folder");
    fs::write(repo.join(".git/info/grafts"), format!("{head}\n")).expect("write");
    assert_state(tmp.path(), &repo, "client-names", "fail");
    if !no_gitleaks() {
        assert_secret(tmp.path(), &repo);
    }
}

#[test]
fn a_config_that_does_not_load_is_unknown_not_a_secret() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file(".gitleaks.toml", b"nonsense [[[\n");
    let found = assert_state(tmp.path(), &repo, "history-secrets", "unknown");
    assert!(found.contains(".gitleaks.toml"), "{found}");
    fs::write(repo.join("a.txt"), key()).expect("write");
    commit(&repo);
    assert_secret(tmp.path(), &repo);
}

#[test]
fn a_scan_that_git_cut_short_is_unknown() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = repo();
    // git warns about a negative pattern, and gitleaks then drops what it found
    fs::write(repo.join(".git/info/attributes"), "!x y\n").expect("write");
    let found = assert_state(tmp.path(), &repo, "history-secrets", "unknown");
    assert!(found.contains("before the end"), "{found}");
}

fn entry(object: &str, finding: &str) -> String {
    format!(
        "[[accepted]]\nobject = \"{object}\"\nfinding = \"{finding}\"\nreason = \"a made up key\"\n"
    )
}

#[test]
fn an_accepted_finding_passes_for_that_object_only() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file("a.txt", key().as_bytes());
    fs::write(repo.join("a.zip"), "PK").expect("write");
    commit(&repo);
    let text_id = answer(&repo, &["rev-parse", "HEAD:a.txt"]);
    let zip_id = answer(&repo, &["rev-parse", "HEAD:a.zip"]);
    let found = assert_secret(tmp.path(), &repo);
    assert!(found.contains(&text_id), "names the object: {found}");
    let list = tmp.path().join("accepted.toml");
    fs::write(
        &list,
        [
            entry(&text_id, "aws-access-token"),
            entry(&zip_id, "not-read"),
        ]
        .concat(),
    )
    .expect("write");
    let args = ["--offline", "--accepted", list.to_str().expect("utf-8")];
    let text = check(tmp.path(), &repo, &args);
    for id in ["history-secrets", "client-names", "private-paths", "emails"] {
        assert!(line(&text, id).starts_with("ok"), "{text}");
    }
    fs::write(repo.join("a.txt"), format!("{}\nchanged\n", key())).expect("write");
    commit(&repo);
    let text = check(tmp.path(), &repo, &args);
    assert!(line(&text, "history-secrets").starts_with("fail"), "{text}");
}

#[test]
fn an_accepted_commit_message_passes() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = repo();
    git(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", &key()],
        SAFE_IDENTITY,
    );
    assert_secret(tmp.path(), &repo);
    let head = answer(&repo, &["rev-parse", "HEAD"]);
    let list = tmp.path().join("accepted.toml");
    fs::write(&list, entry(&head, "aws-access-token")).expect("write");
    let args = ["--offline", "--accepted", list.to_str().expect("utf-8")];
    let text = check(tmp.path(), &repo, &args);
    assert!(line(&text, "history-secrets").starts_with("ok"), "{text}");
}

#[test]
fn a_bad_list_or_one_inside_the_repo_is_refused() {
    let (tmp, repo) = repo();
    let id = "0123456789012345678901234567890123456789";
    let refused = |path: &Path, text: &str| {
        fs::write(path, text).expect("write");
        let list = path.to_str().expect("utf-8");
        let text = check(tmp.path(), &repo, &["--offline", "--accepted", list]);
        assert!(!text.contains("history-secrets"), "{text}");
        assert!(text.contains("cannot use"), "{text}");
    };
    let outside = tmp.path().join("accepted.toml");
    refused(&repo.join("accepted.toml"), &entry(id, "x"));
    refused(&outside, &entry("0123456", "x"));
    refused(&outside, &entry(id, " "));
    refused(&outside, &entry(id, "x").replace("a made up key", " "));
    refused(&outside, &format!("{}note = 1\n", entry(id, "x")));
    refused(&outside, "[[ignored]]\n");
    refused(&outside, "not toml [");
}
