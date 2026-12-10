//! The `public-ready` binary: a thin wrapper over [`public_ready::cli`].

use std::io;
use std::process::ExitCode;

use clap::Parser;
use public_ready::cli::{Cli, run};

fn main() -> io::Result<ExitCode> {
    let cli = Cli::parse();
    run(&cli, &mut io::stdout().lock(), &mut io::stderr().lock())
}
