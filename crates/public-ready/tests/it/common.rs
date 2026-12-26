//! Throwaway git repos for the tests; every name, address and path in them is made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use public_ready::checks_remote::Remote;
use serde_json::Value;

/// The author and committer address of a fixture commit: a reserved name, so it is a safe domain.
pub const SAFE_IDENTITY: &str = "claude@agent.invalid";

/// A LICENSE and a README that names `demo-app`.
pub const GOOD: [(&str, &str); 2] = [("LICENSE", "MIT"), ("README.md", "# Demo App\nhello\n")];

/// A private-registry name invented for the tests; it stands for what a maintainer keeps in a local file.
pub const FIXTURE_PRIVATE_NAME: &str = "acmecorp/widget-internal";

/// A path built from pieces so this file does not hold a home path or the private folder itself.
pub fn home_path() -> String {
    format!("/{}/jane/dev/tool", "home")
}

/// The private folder name, built from pieces.
pub fn private_folder() -> String {
    format!("{}/{}/x.yaml", "registry", "private")
}

/// An address built from pieces, so this file does not hold one.
pub fn mail(user: &str, domain: &str) -> String {
    format!("{user}@{domain}")
}

/// A tailnet host built from pieces, so this file does not hold one.
pub fn tailnet_host() -> String {
    format!("box.tail1234.{}.{}", "ts", "net")
}

pub fn git(repo: &Path, args: &[&str], identity: &str) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "claude")
        .env("GIT_AUTHOR_EMAIL", identity)
        .env("GIT_COMMITTER_NAME", "claude")
        .env("GIT_COMMITTER_EMAIL", identity)
        .output()
        .expect("git runs");
    assert!(
        status.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

/// `tmp/repos/acme/<name>` with `files` committed by `identity`, origin `https://github.com/acme/<name>.git`.
pub fn make_repo_as(tmp: &Path, files: &[(&str, &str)], name: &str, identity: &str) -> PathBuf {
    let repo = tmp.join("repos").join("acme").join(name);
    fs::create_dir_all(&repo).expect("create repo folder");
    git(&repo, &["init", "-q"], identity);
    let url = format!("https://github.com/acme/{name}.git");
    git(&repo, &["remote", "add", "origin", &url], identity);
    for (rel, text) in files {
        let path = repo.join(rel);
        fs::create_dir_all(path.parent().expect("file has a parent")).expect("create folder");
        fs::write(path, text).expect("write file");
    }
    git(&repo, &["add", "-A"], identity);
    git(&repo, &["commit", "-q", "-m", "init"], identity);
    repo
}

/// `make_repo_as` with the safe identity.
pub fn make_repo(tmp: &Path, files: &[(&str, &str)], name: &str) -> PathBuf {
    make_repo_as(tmp, files, name, SAFE_IDENTITY)
}

/// Drop `origin`, so nothing of a check depends on the network.
pub fn without_origin(repo: &Path) {
    git(repo, &["remote", "remove", "origin"], SAFE_IDENTITY);
}

/// An origin whose "mirror" is a local repo.
#[derive(Debug)]
pub struct Origin(pub PathBuf);

impl Remote for Origin {
    fn gh_get(&self, _path: &str) -> (u16, Option<Value>) {
        (0, None)
    }

    fn http_status(&self, _url: &str) -> u16 {
        0
    }

    fn mirror(&self, _url: &str, into: &Path) -> bool {
        let source = self.0.to_str().expect("utf-8 path");
        let target = into.to_str().expect("utf-8 path");
        git(
            &self.0,
            &["clone", "-q", "--mirror", source, target],
            SAFE_IDENTITY,
        );
        true
    }
}

/// `GOOD` plus `extra` files.
pub fn good_plus<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    GOOD.iter().chain(extra.iter()).copied().collect()
}
