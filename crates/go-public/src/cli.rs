//! The command line: `go-public OWNER/REPO... [--apply]`.

use std::path::PathBuf;

use clap::Parser;

/// Make GitHub repos public, only after their checks pass; without `--apply` it only says what it would do.
///
/// Exit codes: 0 ready (or done with `--apply`), 1 refused or not finished, 2 the command line or the config is wrong.
/// Run it again after a failure: it finishes what is missing.
#[derive(Debug, Parser)]
#[command(name = "go-public", version)]
pub struct Cli {
    /// The repos. All are checked first; one refusal and no repo is made public.
    #[arg(required = true, value_name = "OWNER/REPO")]
    pub slugs: Vec<String>,
    /// Make them public and turn on what protects them.
    #[arg(long)]
    pub apply: bool,
    /// The folder with the clones, each at `OWNER/REPO` under it.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub clones: PathBuf,
    /// The clone itself, for one repo.
    #[arg(long, value_name = "DIR", conflicts_with = "clones")]
    pub clone: Option<PathBuf>,
    /// Your own checks and steps (TOML). It is never read from the repo that goes public.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
}
