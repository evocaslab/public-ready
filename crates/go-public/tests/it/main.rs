//! Real local git repos, a GitHub that is a struct: nothing leaves the machine.
//!
//! The modules are `cfg(test)` so clippy treats their helpers as test code (clippy.toml allows `expect` there).

#[cfg(test)]
mod config;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod flow;
#[cfg(test)]
mod runners;
