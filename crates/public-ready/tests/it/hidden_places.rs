//! Places a key or a name can sit in where a plain scan of the patches does not look, and the list of accepted
//! findings. Run through the binary; every key and name is made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::{TempDir, tempdir};

use crate::common::{GOOD, SAFE_IDENTITY, git, make_repo, no_gitleaks, without_origin};

const CLIENT: &str = "zorg portal";

fn key() -> String {
    format!("AKIA{}", "ABCDEFGHIJKLMNOP")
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
    let mut git = Command::new("git");
    // a commit hook sets these, and they name another repo
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            git.env_remove(key);
        }
    }
    let out = git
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
    assert!(!text.contains("AKIA"), "a key is repeated: {text}");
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

fn not_read(object: &str) -> String {
    format!(
        "[[accepted]]\nobject = \"{object}\"\nfinding = \"not-read\"\nreason = \"looked at by hand\"\n"
    )
}

/// An entry for each finding that `line` lists: `(rule, object O, place P, fingerprint F)`.
fn entries(line: &str) -> Vec<String> {
    line.split(" (")
        .filter_map(|part| {
            let (rule, rest) = part.split_once(", object ")?;
            let (object, rest) = rest.split_once(", place ")?;
            let (place, rest) = rest.split_once(", fingerprint ")?;
            let (fingerprint, _) = rest.split_once(')')?;
            Some(format!(
                "[[accepted]]\nobject = \"{object}\"\nplace = \"{place}\"\nfinding = \"{rule}\"\n\
                 fingerprint = \"{fingerprint}\"\nreason = \"a made up key\"\n"
            ))
        })
        .collect()
}

/// The `id` line with these entries accepted.
fn with_accepted(tmp: &Path, repo: &Path, id: &str, entries: &[String]) -> String {
    let list = tmp.join("accepted.toml");
    fs::write(&list, entries.concat()).expect("write");
    let args = ["--offline", "--accepted", list.to_str().expect("utf-8")];
    line(&check(tmp, repo, &args), id).to_owned()
}

fn other_key() -> String {
    format!("AKIA{}", "QRSTUVWXYZ234567")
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
    let mut list = entries(&found);
    list.push(not_read(&zip_id));
    for id in ["history-secrets", "client-names", "private-paths", "emails"] {
        let line = with_accepted(tmp.path(), &repo, id, &list);
        assert!(line.starts_with("ok"), "{line}");
    }
    fs::write(repo.join("a.txt"), format!("{}\nchanged\n", key())).expect("write");
    commit(&repo);
    let line = with_accepted(tmp.path(), &repo, "history-secrets", &list);
    assert!(line.starts_with("fail"), "{line}");
}

#[test]
fn every_finding_of_a_file_is_listed_and_accepted_by_itself() {
    if no_gitleaks() {
        return;
    }
    let text = format!("a = {}\nb = {}\n", key(), other_key());
    let (tmp, repo) = with_file("a.txt", text.as_bytes());
    let list = entries(&assert_secret(tmp.path(), &repo));
    assert_eq!(list.len(), 2, "{list:?}");
    for one in &list {
        let line = with_accepted(
            tmp.path(),
            &repo,
            "history-secrets",
            std::slice::from_ref(one),
        );
        assert!(line.starts_with("fail"), "{line}");
        assert_eq!(entries(&line).len(), 1, "{line}");
    }
    let line = with_accepted(tmp.path(), &repo, "history-secrets", &list);
    assert!(line.starts_with("ok"), "{line}");
}

#[test]
fn more_findings_than_a_line_shows_are_all_listed() {
    if no_gitleaks() {
        return;
    }
    let keys: String = "ABCDEFGHIJKLMNOP"
        .chars()
        .map(|c| format!("AKIA{c}RSTUVWXYZ23456Q\n"))
        .collect::<Vec<String>>()
        .concat();
    let (tmp, repo) = with_file("a.txt", keys.as_bytes());
    let found = assert_secret(tmp.path(), &repo);
    assert_eq!(entries(&found).len(), 16, "{found}");
}

#[test]
fn an_accepted_commit_message_does_not_cover_a_name_at_that_commit() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = repo();
    let message = ["commit", "-q", "--allow-empty", "-m", &key()];
    git(&repo, &message, SAFE_IDENTITY);
    let mut list = entries(&assert_secret(tmp.path(), &repo));
    assert_eq!(list.len(), 1, "{list:?}");
    let judge = |list: &[String]| with_accepted(tmp.path(), &repo, "history-secrets", list);
    assert!(judge(&list).starts_with("ok"), "{}", judge(&list));
    git(&repo, &["branch", &other_key()], SAFE_IDENTITY);
    let line = judge(&list);
    assert!(line.starts_with("fail"), "{line}");
    list.extend(entries(&line));
    // the accepted value itself at another place, and another value at an accepted place
    git(&repo, &["branch", &key()], SAFE_IDENTITY);
    let line = judge(&list);
    assert!(line.starts_with("fail"), "{line}");
    assert_eq!(entries(&line).len(), 1, "{line}");
}

#[test]
fn an_accepted_entry_that_matches_nothing_is_named_and_changes_no_state() {
    if no_gitleaks() {
        return;
    }
    let (tmp, repo) = with_file("a.txt", key().as_bytes());
    let mut list = entries(&assert_secret(tmp.path(), &repo));
    let gone = "0123456789012345678901234567890123456789";
    list.push(not_read(gone));
    // staged, not committed: the checks of the tracked files read it, so its entry is used
    fs::write(repo.join("staged.zip"), "PK").expect("write");
    git(&repo, &["add", "staged.zip"], SAFE_IDENTITY);
    list.push(not_read(&answer(&repo, &["rev-parse", ":staged.zip"])));
    let line = with_accepted(tmp.path(), &repo, "history-secrets", &list);
    assert!(line.starts_with("ok"), "{line}");
    assert!(
        line.ends_with("skip-unused: 1 --accepted entry(s) match nothing, remove them: number 2"),
        "{line}"
    );

    // origin's refs are not read, so nothing is known to be unused
    let url = "https://example.invalid/demo-app.git";
    git(&repo, &["remote", "add", "origin", url], SAFE_IDENTITY);
    let line = with_accepted(tmp.path(), &repo, "history-secrets", &list);
    assert!(line.starts_with("unknown"), "{line}");
    assert!(!line.contains("skip-unused"), "{line}");
}

#[test]
fn no_entry_is_unused_when_the_scan_did_not_finish_or_failed() {
    if no_gitleaks() {
        return;
    }
    let gone = not_read("0123456789012345678901234567890123456789");
    // the repo's own config does not load, so its rules did not run
    let (tmp, repo) = with_file(".gitleaks.toml", b"nonsense [[[\n");
    let line = with_accepted(
        tmp.path(),
        &repo,
        "history-secrets",
        std::slice::from_ref(&gone),
    );
    assert!(line.starts_with("unknown"), "{line}");
    assert!(!line.contains("skip-unused"), "{line}");

    let (tmp, repo) = with_file("a.txt", key().as_bytes());
    let line = with_accepted(tmp.path(), &repo, "history-secrets", &[gone]);
    assert!(line.starts_with("fail"), "{line}");
    assert!(!line.contains("skip-unused"), "{line}");
}

/// A PNG picture with these chunks before its end.
fn png(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let header: (&[u8; 4], &[u8]) = (b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
    let pixels: (&[u8; 4], &[u8]) = (b"IDAT", b"x\x9cc\0\0\0\x02\0\x01");
    for (kind, data) in [header, pixels]
        .iter()
        .chain(chunks)
        .chain([&(b"IEND", &[][..])])
    {
        let size = u32::try_from(data.len()).expect("a small chunk");
        bytes.extend(size.to_be_bytes());
        bytes.extend(*kind);
        bytes.extend(*data);
        bytes.extend([0; 4]);
    }
    bytes
}

/// A plain tar archive with one file.
fn tar(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut all = vec![0; 512];
    for (to, from) in all.iter_mut().zip(name.as_bytes()) {
        *to = *from;
    }
    all.extend(bytes);
    all.resize(all.len().next_multiple_of(512) + 1024, 0);
    all
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn what_cannot_be_opened_surely_is_unknown() {
    let with = |start: &[u8], rest: &[u8]| [start, rest].concat();
    let packed = b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x4b\x4c\x4a\x06\0\xc2\x41\x24\x35\x03\0\0\0";
    let extra_ico = with(&ico(&png(&[])), b"rest");
    let half_utf16 = with(&with(b"\xff\xfe", &utf16("text\n")), b"\0\xd8\0\xd8");
    for (name, bytes) in [
        ("a.tar", tar("a.gz", packed)),
        (
            "a",
            b"\x5d\0\0\x80\0\xff\xff\xff\xff\xff\xff\xff\xff\0\x30\x98\x88\x98\x46\x7e".to_vec(),
        ),
        (
            "b",
            b"\x5d\x11\x01\x80\x01\xfe\xff\xe1\x98\x88\x46\x7e\x9e".to_vec(),
        ),
        ("ztxt.png", png(&[(b"zTXt", b"Comment\0\0x\x9cKLJ\x06\0")])),
        (
            "itxt.png",
            png(&[(b"iTXt", b"Comment\0\x01\0\0\0x\x9cKLJ\x06\0")]),
        ),
        ("exif.png", png(&[(b"eXIf", b"II*\0")])),
        ("own.png", png(&[(b"prVt", b"anything")])),
        ("after.png", with(&png(&[]), b"rest")),
        ("cut.png", b"\x89PNG\r\n\x1a\n\0\0\xff\xffIDAT".to_vec()),
        ("a.ico", extra_ico),
        (
            "a.bin",
            with(b"\x01\x02\x03\0\0\x04 text", &utf16("\u{e9}\u{44f}text")),
        ),
        ("a.jpg", b"\xff\xd8\xff\xe1\0\x08Exif\0\0\xff\xd9".to_vec()),
        ("a.txt", half_utf16),
        (
            "cyrillic.txt",
            b"\xcf\xf0\xe8\xe2\xe5\xf2 \xec\xe8\xf0\n".to_vec(),
        ),
    ] {
        let (tmp, repo) = with_file(name, &bytes);
        for id in ["client-names", "private-paths", "emails"] {
            let found = assert_state(tmp.path(), &repo, id, "unknown");
            assert!(found.contains(name), "{found}");
        }
        if !no_gitleaks() {
            assert_state(tmp.path(), &repo, "history-secrets", "unknown");
        }
    }
}

/// An icon that holds one picture.
fn ico(picture: &[u8]) -> Vec<u8> {
    let mut bytes = b"\0\0\x01\0\x01\0\x10\x10\0\0\x01\0\x20\0".to_vec();
    let size = u32::try_from(picture.len()).expect("a small picture");
    bytes.extend(size.to_le_bytes());
    bytes.extend(22_u32.to_le_bytes());
    bytes.extend(picture);
    bytes
}

#[test]
fn text_and_plain_pictures_are_read_to_the_end() {
    let note = |text: &str| [b"Comment\0", text.as_bytes()].concat();
    let international = |text: &str| [&b"Comment\0\0\0en\0\0"[..], text.as_bytes()].concat();
    let bom = |text: &str| [&b"\xff\xfe"[..], &utf16(text)].concat();
    for (name, clean, named) in [
        ("empty", Vec::new(), None),
        (
            "a.txt",
            "\u{441}\u{43b}\u{43e}\u{432}\u{43e}\n".into(),
            None,
        ),
        ("ansi.txt", b"\x1b[1mbold\x1b[0m\x0c\r\n".to_vec(), None),
        (
            "utf16.txt",
            bom("text \u{44f}\n"),
            Some(bom(&format!("{CLIENT}\n"))),
        ),
        ("a.png", png(&[(b"pHYs", &[0; 9])]), None),
        (
            "a.png",
            png(&[(b"tEXt", &note("hello"))]),
            Some(png(&[(b"tEXt", &note(CLIENT))])),
        ),
        (
            "a.png",
            png(&[(
                b"iTXt",
                &international("\u{441}\u{43b}\u{43e}\u{432}\u{43e}"),
            )]),
            Some(png(&[(b"iTXt", &international(CLIENT))])),
        ),
        (
            "a.ico",
            ico(&png(&[])),
            Some(ico(&png(&[(b"tEXt", &note(CLIENT))]))),
        ),
    ] {
        let (tmp, repo) = with_file(name, &clean);
        assert_state(tmp.path(), &repo, "client-names", "ok");
        if !no_gitleaks() {
            assert_state(tmp.path(), &repo, "history-secrets", "ok");
        }
        if let Some(named) = named {
            let (tmp, repo) = with_file(name, &named);
            assert_state(tmp.path(), &repo, "client-names", "fail");
        }
    }
}

/// `count` keys that differ, parted by a space.
fn keys(count: usize) -> String {
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let letter = |index: usize| char::from(*letters.get(index % 32).unwrap_or(&b'A'));
    (0..count)
        .map(|n| format!("AKIA{}{}KQ3WZ7RT5XM2PV ", letter(n), letter(n / 32)))
        .collect::<Vec<String>>()
        .concat()
}

#[test]
fn a_key_anywhere_in_a_long_line_or_a_long_file_is_found() {
    if no_gitleaks() {
        return;
    }
    // every key around the places where gitleaks ends a part it reads
    for (at, filler) in [
        (99_800, "word "),
        (124_700, "word "),
        (79_800, "word "),
        (124_700, "a line\n"),
    ] {
        let mut text = filler.repeat(at / filler.len());
        text.push_str(&keys(30));
        text.push_str(&filler.repeat(30_000));
        let bytes = [&b"\xff\xfe"[..], &utf16(&text)].concat();
        let (tmp, repo) = with_file("a.txt", &bytes);
        let found = assert_secret(tmp.path(), &repo);
        assert_eq!(entries(&found).len(), 30, "{at} {filler:?}: {found}");
        let line = text
            .lines()
            .take_while(|line| !line.contains("AKIA"))
            .count()
            + 1;
        assert!(found.contains(&format!("place line {line},")), "{found}");
    }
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
    refused(&repo.join("accepted.toml"), &not_read(id));
    let full = entries(&format!(
        "x (rule, object {id}, place line 1, fingerprint 0123)"
    ))
    .concat();
    for key in ["object", "place", "finding", "fingerprint", "reason"] {
        let without: String = full
            .split_inclusive('\n')
            .filter(|line| !line.starts_with(key))
            .collect();
        refused(&outside, &without);
    }
    refused(&outside, &format!("{}place = \"line 1\"\n", not_read(id)));
    refused(&outside, &not_read("0123456"));
    refused(&outside, &full.replace("a made up key", " "));
    refused(&outside, &format!("{full}note = 1\n"));
    refused(&outside, "[[ignored]]\n");
    refused(&outside, "not toml [");
}
