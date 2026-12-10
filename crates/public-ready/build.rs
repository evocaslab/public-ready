//! Build stamp: `git describe` of the checkout goes into `PUBLIC_READY_BUILD`, shown by `public-ready --version`.
//! Outside a git checkout the stamp is `unknown`.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    let stamp =
        git(&["describe", "--always", "--dirty", "--tags"]).unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=PUBLIC_READY_BUILD={stamp}");
    println!("cargo:rerun-if-changed=build.rs");
    // The HEAD log grows on every commit and checkout, also in a linked worktree.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"])
        && Path::new(&log).exists()
    {
        println!("cargo:rerun-if-changed={log}");
    }
}
