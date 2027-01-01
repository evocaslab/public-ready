//! The command line: `public-ready check REPO [--private-names FILE] [--offline]`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::accepted::Accepted;
use crate::checks_remote::{LiveRemote, registry_entries};
use crate::git::base_name;
use crate::private_names::{DenyList, TreeOptions};
use crate::{
    Options, agent, descriptions, fresh_history, identity_leak, ommascore, private_names, render,
    run_checks, verdict,
};

/// What `check` prints.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Format {
    /// One aligned line per check, then the verdict word.
    #[default]
    Line,
    /// One `OmmaScore` `check-result/1` JSON record per check; the `strict@1` verdict goes to stderr. Exit code: 0
    /// accept with no unknown, 1 reject, 2 accept with an unknown, or undecidable (unreadable repo or names file).
    Ommascore,
}

/// Check that a repo is ready to go public.
#[derive(Debug, Parser)]
#[command(name = "public-ready", version = concat!(env!("CARGO_PKG_VERSION"), " (", env!("PUBLIC_READY_BUILD"), ")"), about, long_about = None)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// One line per check (`ok`, `fail` or `unknown`); exit 1 when any fails, 2 when none fails but some is
    /// unknown, 0 when all pass.
    Check {
        /// The repo's folder.
        repo: PathBuf,
        /// A file with one private repo name (`owner/repo`) per line; a name found in a tracked file or the history
        /// fails `private-paths`, and without any name a clean one is `unknown`. Blank lines and lines starting with
        /// `#` are ignored. Keep the file out of git.
        #[arg(long, value_name = "FILE")]
        private_names: Option<PathBuf>,
        /// A file with one client name per line (repo or display name); one found anywhere in the history, tags or
        /// origin's refs fails `client-names`. Same format as `--private-names`. Keep the file out of git.
        #[arg(long, value_name = "FILE")]
        client_names: Option<PathBuf>,
        /// A TOML file of accepted findings, one `[[accepted]]` table each: `object`, `place`, `finding` (the rule) and
        /// `fingerprint` as `history-secrets` prints them, and `reason`; for a file not read in full `object`,
        /// `finding = "not-read"` and `reason`. A file inside REPO is refused.
        #[arg(long, value_name = "FILE")]
        accepted: Option<PathBuf>,
        /// Do not read GitHub or the docs site: `github-description`, `github-settings`, `old-runs` and `docs-site` print
        /// `unknown`.
        #[arg(long)]
        offline: bool,
        /// Run only the cheap checks (`private-paths`, `emails`, `license-readme`, `agents-disclosure`,
        /// `self-hosted`): no history scan, no network.
        #[arg(long)]
        quick: bool,
        /// The output; with `ommascore` the exit code is the `strict@1` verdict's.
        #[arg(long, value_enum, default_value_t)]
        format: Format,
        /// The registry folder: `shared/*.yaml` (entries with `url:` and `description:`), optional `private/*.yaml`
        /// and `security-allow.yaml`. Without it `registry-plan` prints `unknown`.
        #[arg(long, value_name = "DIR")]
        registry: Option<PathBuf>,
        /// The external scanner binary `public-profile` runs (also `PUBLIC_READY_SCANNER`); without it that check
        /// prints `unknown`.
        #[arg(long, value_name = "FILE", env = "PUBLIC_READY_SCANNER")]
        scanner: Option<PathBuf>,
        /// The scanner's rules folder (also `PUBLIC_READY_RULES`).
        #[arg(long, value_name = "DIR", env = "PUBLIC_READY_RULES")]
        rules: Option<PathBuf>,
        /// Print one JSON document (`schema_version`, `results`, `verdict`) instead of the lines; same exit codes. Not
        /// with `--format`, which names a different output.
        #[arg(long, conflicts_with = "format")]
        json: bool,
    },
    /// Print the commands, report keys and exit codes for an AI agent or a script.
    AgentHelp,
    /// Exit 0 when the registry lists `owner/repo` as public (`public: true` or `visibility: public`), else 1.
    IsPublic {
        /// `owner/repo`.
        slug: String,
        /// The registry folder (`shared/*.yaml`).
        #[arg(long, value_name = "DIR")]
        registry: PathBuf,
    },
    /// Copy a repo's tracked files into a new repo with one commit (a fresh history); the old repo is untouched.
    FreshHistory {
        /// What to do.
        #[command(subcommand)]
        action: FreshAction,
    },
    /// Find the names of a deny-list kept out of git; a hit shows `rule#N`, never the name. Exit 1 on a hit, 2 when
    /// the list is missing, empty or invalid, or git fails.
    PrivateNames {
        /// What to search.
        #[command(subcommand)]
        action: NamesAction,
    },
    /// Find commits whose name or e-mail leaks a machine, and clones whose own config sets `user.*`; without a
    /// subcommand it runs `check`. Exit 1 on any finding.
    IdentityLeak {
        /// What to do.
        #[command(subcommand)]
        action: Option<LeakAction>,
    },
    /// Every public repo of the owners: one line per bad description; exit 1 on any, 2 when an owner is unread.
    Descriptions {
        /// GitHub owners; default: every owner in the registry's `shared/*.yaml`.
        owners: Vec<String>,
        /// The registry folder (`shared/*.yaml`, entries with `url:` and `description:`).
        #[arg(long, value_name = "DIR")]
        registry: Option<PathBuf>,
    },
}

/// The `fresh-history` actions.
#[derive(Debug, Subcommand)]
pub enum FreshAction {
    /// Print the dry run: counts, risks, what stays behind; changes nothing.
    Plan {
        /// A folder, `owner/repo` or a bare repo name (looked up under `--root`).
        repo: String,
        /// The folder holding `repos/<owner>/<repo>`.
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
    },
    /// Copy the tracked files into a new local repo (one commit), verify them byte for byte, print the next steps.
    Apply {
        /// A folder, `owner/repo` or a bare repo name (looked up under `--root`).
        repo: String,
        /// The new folder; it must not exist.
        target: PathBuf,
        /// The folder holding `repos/<owner>/<repo>`.
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
    },
}

/// The `private-names` actions.
#[derive(Debug, Subcommand)]
pub enum NamesAction {
    /// Hits in the tracked files and file names of each repo.
    Tree {
        /// Repo folders.
        #[arg(required = true)]
        repos: Vec<PathBuf>,
        /// The deny-list.
        #[command(flatten)]
        list: DenyArg,
        /// Read only the NUL-separated `name[TAB new name]` items on stdin.
        #[arg(long)]
        files_stdin: bool,
        /// Drop the content hits the list's `exceptions` allow.
        #[arg(long)]
        apply_exceptions: bool,
    },
    /// Commits in any ref whose message or diff holds a hit.
    History {
        /// Repo folders.
        #[arg(required = true)]
        repos: Vec<PathBuf>,
        /// The deny-list.
        #[command(flatten)]
        list: DenyArg,
    },
    /// For a commit hook: hits in the staged added lines and file names that the base ref does not hold.
    Staged {
        /// The repo's folder.
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// The deny-list.
        #[command(flatten)]
        list: DenyArg,
        /// Lines and files this ref already holds are not new.
        #[arg(long, default_value = "origin/main", value_name = "REF")]
        base: String,
    },
    /// The number of rules in the list, never the names.
    Rules {
        /// The deny-list.
        #[command(flatten)]
        list: DenyArg,
    },
}

/// The deny-list input.
#[derive(Args, Debug)]
pub struct DenyArg {
    /// The deny-list (TOML: `names`, `patterns`, `exceptions`). Keep the file out of git.
    #[arg(long, value_name = "FILE")]
    pub deny_list: PathBuf,
}

/// The `identity-leak` actions.
#[derive(Debug, Subcommand)]
pub enum LeakAction {
    /// `owner/repo: N` flagged commits per clone (0 is clean), findings indented below; exit 1 on any.
    Check {
        /// `owner/repo` or `repo`; default every clone and the root itself.
        repos: Vec<String>,
        /// The folder holding `repos/` and `registry/shared/machines.yaml`.
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
        /// An extra name to treat as a host (repeatable).
        #[arg(long = "host", value_name = "NAME")]
        hosts: Vec<String>,
    },
    /// Clones whose own git config still has a `[user]` section, with the command that removes it (read-only).
    Config {
        /// `owner/repo` or `repo`; default every clone and the root itself.
        repos: Vec<String>,
        /// The folder holding `repos/`.
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
    },
}

/// The names in a `--private-names` file: trimmed, lower case, without blanks and `#` comments.
pub fn read_private_names(path: &Path) -> io::Result<Vec<String>> {
    let text = fs::read_to_string(path)?;
    let names: BTreeSet<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_lowercase)
        .collect();
    Ok(names.into_iter().collect())
}

/// Run the command, writing results to `out` and problems with the arguments to `err`; returns the exit code.
pub fn run(cli: &Cli, out: &mut dyn Write, err: &mut dyn Write) -> io::Result<ExitCode> {
    match &cli.command {
        Command::Check {
            repo,
            private_names,
            client_names,
            accepted,
            offline,
            quick,
            format,
            registry,
            scanner,
            rules,
            json,
        } => run_check(
            repo,
            Lists {
                private_names: private_names.as_deref(),
                client_names: client_names.as_deref(),
                accepted: accepted.as_deref(),
            },
            if *json {
                Output::Json
            } else {
                Output::Format(*format)
            },
            &Options {
                private_names: Vec::new(),
                client_names: None,
                offline: *offline,
                registry: registry.clone(),
                scanner: scanner.clone(),
                rules: rules.clone(),
                remote: None,
                quick: *quick,
                accepted: Accepted::default(),
                mirrored: None,
            },
            out,
            err,
        ),
        Command::AgentHelp => {
            write!(out, "{}", agent::AGENT_HELP)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::IsPublic { slug, registry } => {
            let wanted = slug.to_lowercase();
            let public =
                registry_entries(&registry.join("shared"))?
                    .iter()
                    .any(|(found, entry)| {
                        *found == wanted
                            && (entry.get("public").is_some_and(|v| v == "true")
                                || entry.get("visibility").is_some_and(|v| v == "public"))
                    });
            writeln!(out, "{}", if public { "public" } else { "not public" })?;
            Ok(ExitCode::from(u8::from(!public)))
        }
        Command::FreshHistory { action } => Ok(ExitCode::from(match action {
            FreshAction::Plan { repo, root } => fresh_history::plan(repo, root, out, err)?,
            FreshAction::Apply { repo, target, root } => {
                fresh_history::apply(repo, target, root, out, err)?
            }
        })),
        Command::PrivateNames { action } => match run_names(action, out) {
            Ok(code) => Ok(ExitCode::from(code)),
            Err(error) => {
                writeln!(err, "private-names: {error}")?;
                Ok(ExitCode::from(2))
            }
        },
        Command::IdentityLeak { action } => {
            let default = LeakAction::Check {
                repos: Vec::new(),
                root: PathBuf::from("."),
                hosts: Vec::new(),
            };
            Ok(ExitCode::from(match action.as_ref().unwrap_or(&default) {
                LeakAction::Check { repos, root, hosts } => {
                    identity_leak::check(root, repos, hosts, out)?
                }
                LeakAction::Config { repos, root } => identity_leak::config(root, repos, out)?,
            }))
        }
        Command::Descriptions { owners, registry } => Ok(ExitCode::from(descriptions::run(
            owners,
            registry.as_deref(),
            &LiveRemote,
            out,
        )?)),
    }
}

/// `private-names`: the hits, one line each; returns 1 when there is one.
fn run_names(action: &NamesAction, out: &mut dyn Write) -> io::Result<u8> {
    match action {
        NamesAction::Tree {
            repos,
            list,
            files_stdin,
            apply_exceptions,
        } => {
            let deny = DenyList::read(&list.deny_list)?;
            let only = if *files_stdin {
                let items = io::read_to_string(io::stdin().lock())?;
                Some(renames(&items))
            } else {
                None
            };
            let options = TreeOptions {
                only,
                apply_exceptions: *apply_exceptions,
            };
            report_repos(repos, "tree", out, |repo| {
                private_names::tree_hits(repo, &deny, &options)
            })
        }
        NamesAction::History { repos, list } => {
            let deny = DenyList::read(&list.deny_list)?;
            report_repos(repos, "history", out, |repo| {
                private_names::history_hits(repo, &deny)
            })
        }
        NamesAction::Staged { repo, list, base } => {
            let deny = DenyList::read(&list.deny_list)?;
            let hits = private_names::staged_hits(repo, &deny, base)?;
            for hit in &hits {
                writeln!(out, "{hit}")?;
            }
            Ok(u8::from(!hits.is_empty()))
        }
        NamesAction::Rules { list } => {
            let deny = DenyList::read(&list.deny_list)?;
            writeln!(
                out,
                "{} rule(s) in {}",
                deny.rule_count(),
                list.deny_list.display()
            )?;
            Ok(0)
        }
    }
}

/// The `--files-stdin` items: `name`, or `name TAB new name`, separated by NUL.
fn renames(items: &str) -> BTreeMap<String, String> {
    items
        .split('\0')
        .map(|item| item.split_once('\t').unwrap_or((item, "")))
        .map(|(name, new)| (name.to_owned(), new.to_owned()))
        .collect()
}

/// Every hit of each repo behind the folder's name, then the repo's count.
fn report_repos(
    repos: &[PathBuf],
    label: &str,
    out: &mut dyn Write,
    scan: impl Fn(&Path) -> io::Result<Vec<String>>,
) -> io::Result<u8> {
    let mut found = false;
    for repo in repos {
        let hits = scan(repo)?;
        let name = base_name(repo);
        for hit in &hits {
            writeln!(out, "{name}: {hit}")?;
        }
        writeln!(out, "{name}: {label} {} hit(s)", hits.len())?;
        found |= !hits.is_empty();
    }
    Ok(u8::from(found))
}

/// What one `check` run writes: `--json`, or the `--format` one.
#[derive(Clone, Copy)]
enum Output {
    Json,
    Format(Format),
}

/// The files `check` reads besides the repo.
#[derive(Clone, Copy)]
struct Lists<'a> {
    private_names: Option<&'a Path>,
    client_names: Option<&'a Path>,
    accepted: Option<&'a Path>,
}

/// `check`: one line or record per check, then the verdict; `options` has everything but what the `lists` files hold.
fn run_check(
    repo: &Path,
    lists: Lists<'_>,
    output: Output,
    options: &Options,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<ExitCode> {
    // An input that cannot be read exits 1 in the line format; an `OmmaScore` exit 1 would read as a reject.
    let refused = ExitCode::from(match output {
        Output::Json | Output::Format(Format::Line) => 1,
        Output::Format(Format::Ommascore) => 2,
    });
    let Ok(folder) = fs::canonicalize(repo) else {
        writeln!(err, "unknown repo {}", repo.display())?;
        return Ok(refused);
    };
    if !folder.is_dir() {
        writeln!(err, "unknown repo {}", repo.display())?;
        return Ok(refused);
    }
    let names = match lists.private_names {
        Some(path) => match read_private_names(path) {
            Ok(names) => names,
            Err(error) => {
                writeln!(err, "cannot read {}: {error}", path.display())?;
                return Ok(refused);
            }
        },
        None => Vec::new(),
    };
    let mut options = options.clone();
    options.private_names = names;
    if let Some(path) = lists.client_names {
        match read_private_names(path) {
            Ok(found) => options.client_names = Some(found),
            Err(error) => {
                writeln!(err, "cannot read {}: {error}", path.display())?;
                return Ok(refused);
            }
        }
    }
    if let Some(path) = lists.accepted {
        match Accepted::read(path, &folder) {
            Ok(found) => options.accepted = found,
            Err(error) => {
                writeln!(err, "cannot use {}: {error}", path.display())?;
                return Ok(refused);
            }
        }
    }
    let rows = run_checks(&folder, &options);
    let owner = folder.parent().map_or_else(String::new, base_name);
    let subject = format!("{owner}/{}", base_name(&folder));
    let code = match output {
        Output::Json => {
            writeln!(out, "{}", agent::report(&subject, &rows))?;
            verdict(&rows).1
        }
        Output::Format(Format::Line) => {
            for row in &rows {
                writeln!(out, "{}", render(row))?;
            }
            let (word, code) = verdict(&rows);
            writeln!(out, "{word} {subject}")?;
            code
        }
        Output::Format(Format::Ommascore) => {
            let records = ommascore::records(&subject, &rows);
            for record in &records {
                writeln!(out, "{}", serde_json::to_string(record)?)?;
            }
            let judged = ommascore::judge(&records)?;
            writeln!(err, "{judged}")?;
            ommascore::exit_code(&records, &judged)
        }
    };
    Ok(ExitCode::from(code))
}
