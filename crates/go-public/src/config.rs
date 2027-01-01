//! The `--config` file: your own checks and steps around the switch.
//!
//! An unknown key is an error: a misspelled check must not be skipped in silence.

use std::fs;
use std::path::Path;

use toml::{Table, Value};

/// A command of the config: its name in the output and its words, run without a shell.
#[derive(Clone, Debug)]
pub struct Hook {
    /// The name in the output.
    pub name: String,
    /// What it does, for the dry run; empty: its words are shown.
    pub says: String,
    /// The program and its arguments; `{slug}` and `{clone}` are replaced.
    pub run: Vec<String>,
}

/// Everything the config can change.
#[derive(Clone, Debug)]
pub struct Config {
    /// The program behind the built-in check.
    pub ready: Vec<String>,
    /// More checks; each must exit 0.
    pub checks: Vec<Hook>,
    /// Steps right after the switch, before the settings.
    pub after_switch: Vec<Hook>,
    /// Steps at the very end, when the repo is public, protected and passes every check.
    pub after_all: Vec<Hook>,
    /// Extra refs of origin to fetch before the checks (refspecs).
    pub fetch: Vec<String>,
    /// Actions variables removed before the switch, such as one that names a self-hosted runner.
    pub drop_variables: Vec<String>,
    /// Refuse a repo that a self-hosted runner group of the organization serves.
    pub runner_groups: bool,
    /// Cancel and rerun the default branch's runs that wait for a self-hosted runner.
    pub restart_runs: bool,
    /// The ruleset's name.
    pub ruleset: String,
    /// The pull request jobs the ruleset requires.
    pub required_checks: Vec<String>,
    /// Let the repo's admins bypass the ruleset.
    pub admin_bypass: bool,
    /// The command to name in `then: ...`; empty: this program's own.
    pub again: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ready: ["public-ready", "check", "{clone}"]
                .map(str::to_owned)
                .to_vec(),
            checks: Vec::new(),
            after_switch: Vec::new(),
            after_all: Vec::new(),
            fetch: Vec::new(),
            drop_variables: Vec::new(),
            runner_groups: true,
            restart_runs: false,
            ruleset: "default branch protected".to_owned(),
            required_checks: Vec::new(),
            admin_bypass: true,
            again: String::new(),
        }
    }
}

/// Read the config file; the error says which key is wrong.
pub fn read(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
    parse(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// The config in `text`.
pub fn parse(text: &str) -> Result<Config, String> {
    let table: Table = text
        .parse()
        .map_err(|why: toml::de::Error| why.message().to_owned())?;
    let mut config = Config::default();
    for (key, value) in &table {
        match key.as_str() {
            "ready" => config.ready = command(key, value)?,
            "check" => config.checks = hooks(key, value)?,
            "after_switch" => config.after_switch = hooks(key, value)?,
            "after_all" => config.after_all = hooks(key, value)?,
            "fetch" => config.fetch = words(key, value)?,
            "drop_variables" => config.drop_variables = words(key, value)?,
            "runner_groups" => config.runner_groups = switch(key, value)?,
            "restart_runs" => config.restart_runs = switch(key, value)?,
            "ruleset" => config.ruleset = word(key, value)?,
            "required_checks" => config.required_checks = words(key, value)?,
            "admin_bypass" => config.admin_bypass = switch(key, value)?,
            "again" => config.again = word(key, value)?,
            _ => return Err(format!("unknown key `{key}`")),
        }
    }
    let plain = |name: &String| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if let Some(name) = config.drop_variables.iter().find(|name| !plain(name)) {
        return Err(format!(
            "`drop_variables`: `{name}` is no Actions variable name"
        ));
    }
    Ok(config)
}

fn word(key: &str, value: &Value) -> Result<String, String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("`{key}` is a text that is not empty"))
}

fn switch(key: &str, value: &Value) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("`{key}` is true or false"))
}

fn words(key: &str, value: &Value) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("`{key}` is a list of texts"))?
        .iter()
        .map(|item| word(key, item))
        .collect()
}

fn command(key: &str, value: &Value) -> Result<Vec<String>, String> {
    let found = words(key, value)?;
    if found.is_empty() {
        return Err(format!("`{key}` names no program"));
    }
    Ok(found)
}

fn hooks(key: &str, value: &Value) -> Result<Vec<Hook>, String> {
    let wrong = || format!("`{key}` is written as [[{key}]] tables");
    let mut found = Vec::new();
    for item in value.as_array().ok_or_else(wrong)? {
        let table = item.as_table().ok_or_else(wrong)?;
        if let Some(extra) = table
            .keys()
            .find(|name| !["name", "says", "run"].contains(&name.as_str()))
        {
            return Err(format!("[[{key}]]: unknown key `{extra}`"));
        }
        let needed = |name: &str| {
            table
                .get(name)
                .ok_or_else(|| format!("[[{key}]] has no `{name}`"))
        };
        found.push(Hook {
            name: word("name", needed("name")?)?,
            says: table
                .get("says")
                .map_or_else(|| Ok(String::new()), |text| word("says", text))?,
            run: command("run", needed("run")?)?,
        });
    }
    Ok(found)
}
