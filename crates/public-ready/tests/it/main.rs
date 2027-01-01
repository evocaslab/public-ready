//! Integration tests in one crate (one build, shared fixtures): checks on throwaway git repos and the binary.
//!
//! The modules are `cfg(test)` so clippy treats their helpers as test code (clippy.toml allows `expect` there).

#[cfg(test)]
mod called_workflows;
#[cfg(test)]
mod checks;
#[cfg(test)]
mod checks_community;
#[cfg(test)]
mod checks_files;
#[cfg(test)]
mod checks_game;
#[cfg(test)]
mod checks_history;
#[cfg(test)]
mod checks_licensing;
#[cfg(test)]
mod checks_remote;
#[cfg(test)]
mod cli;
#[cfg(test)]
mod common;
#[cfg(test)]
mod false_pass;
#[cfg(test)]
mod hidden_places;
#[cfg(test)]
mod history_identity;
#[cfg(test)]
mod history_secrets;
#[cfg(test)]
mod ommascore;
#[cfg(test)]
mod private_names;
#[cfg(test)]
mod pull_request_jobs;
#[cfg(test)]
mod repo_name_match;
