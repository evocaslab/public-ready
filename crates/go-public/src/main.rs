//! The `go-public` binary: a thin wrapper over [`go_public::run`].

use std::io;
use std::process::ExitCode;

use clap::Parser;
use go_public::cli::Cli;
use go_public::github::Live;

fn main() -> io::Result<ExitCode> {
    let code = go_public::run(&Cli::parse(), &Live, &mut io::stdout().lock())?;
    Ok(ExitCode::from(code))
}
