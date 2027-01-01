//! What protects a public repo: each setting is turned on only when it is off, and read back.

use std::path::Path;

use public_ready::runners::pull_request_jobs;
use serde_json::{Value, json};

use crate::config::Config;
use crate::github::Repo;

/// GitHub Actions' app id: only a check it reports counts.
const ACTIONS_APP: u32 = 15368;
/// The repository role "admin".
const ADMIN_ROLE: u32 = 5;
const SCANNERS: [&str; 2] = ["secret_scanning", "secret_scanning_push_protection"];
const APPROVAL: &str = "all_external_contributors";
const APPROVAL_PATH: &str = "/actions/permissions/fork-pr-contributor-approval";

/// One setting: its name, how to read it and how to turn it on.
struct Setting {
    name: &'static str,
    is_on: fn(&Repo<'_>) -> Result<bool, String>,
    turn_on: fn(&Repo<'_>) -> Result<(), String>,
}

const SETTINGS: [Setting; 3] = [
    Setting {
        name: "secret scanning and push protection",
        is_on: |repo| {
            let data = repo.read("")?;
            Ok(SCANNERS
                .iter()
                .all(|name| data["security_and_analysis"][name]["status"] == "enabled"))
        },
        turn_on: |repo| {
            let on = json!({"status": "enabled"});
            let body = json!({"security_and_analysis": {SCANNERS[0]: on, SCANNERS[1]: on}});
            repo.send("PATCH", "", &body)
        },
    },
    Setting {
        name: "private vulnerability reports",
        is_on: |repo| Ok(repo.read("/private-vulnerability-reporting")?["enabled"] == true),
        turn_on: |repo| repo.call("PUT", "/private-vulnerability-reporting"),
    },
    Setting {
        name: "approval for outside contributors' workflow runs",
        is_on: |repo| Ok(repo.read(APPROVAL_PATH)?["approval_policy"] == APPROVAL),
        turn_on: |repo| repo.send("PUT", APPROVAL_PATH, &json!({"approval_policy": APPROVAL})),
    },
];

/// Turn on everything that is missing. The error names all that is still off, then why.
pub fn secure(
    repo: &Repo<'_>,
    clone: &Path,
    config: &Config,
    say: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let ruleset = format!("ruleset '{}'", config.ruleset);
    for (index, setting) in SETTINGS.iter().enumerate() {
        let line = turn_on(repo, setting).map_err(|why| {
            let left: Vec<_> = SETTINGS
                .iter()
                .skip(index)
                .map(|one| one.name)
                .chain([ruleset.as_str()])
                .collect();
            format!("{} ({why})", left.join(", "))
        })?;
        say(&line)?;
    }
    let line = protect(repo, clone, config).map_err(|why| format!("{ruleset} ({why})"))?;
    say(&line)
}

fn turn_on(repo: &Repo<'_>, setting: &Setting) -> Result<String, String> {
    let name = setting.name;
    if (setting.is_on)(repo)? {
        return Ok(format!("already on: {name}"));
    }
    (setting.turn_on)(repo)?;
    if (setting.is_on)(repo)? {
        Ok(format!("on: {name}"))
    } else {
        Err("it was set but does not read back as on".to_owned())
    }
}

/// Why the ruleset could not be set: a required check that no pull request reports blocks every merge.
pub fn missing_jobs(clone: &Path, config: &Config) -> Result<Vec<String>, String> {
    if config.required_checks.is_empty() {
        return Ok(Vec::new());
    }
    let jobs = pull_request_jobs(clone).map_err(|why| why.to_string())?;
    Ok(config
        .required_checks
        .iter()
        .filter(|name| !jobs.contains(*name))
        .map(|name| {
            format!("no pull request workflow has the job {name}, so the ruleset cannot be set")
        })
        .collect())
}

fn protect(repo: &Repo<'_>, clone: &Path, config: &Config) -> Result<String, String> {
    let name = &config.ruleset;
    match enforcement(repo, name)?.as_deref() {
        Some("active") => return Ok(format!("already on: ruleset '{name}'")),
        Some(other) => {
            return Err(format!(
                "it is there and is {other}; make it active in the repo's Settings, Rules"
            ));
        }
        None => {}
    }
    let missing = missing_jobs(clone, config)?;
    if !missing.is_empty() {
        return Err(missing.join("; "));
    }
    repo.send("POST", "/rulesets", &ruleset(config))?;
    if enforcement(repo, name)?.as_deref() == Some("active") {
        Ok(format!("on: ruleset '{name}'"))
    } else {
        Err("it was set but does not read back as active".to_owned())
    }
}

/// How the repo enforces the ruleset `name`: an active one wins; `None` when there is none.
fn enforcement(repo: &Repo<'_>, name: &str) -> Result<Option<String>, String> {
    let all = repo.read("/rulesets?per_page=100")?;
    let states: Vec<_> = all
        .as_array()
        .ok_or("the rulesets could not be read")?
        .iter()
        .filter(|one| one["name"] == name)
        .map(|one| one["enforcement"].as_str().unwrap_or("unreadable"))
        .collect();
    let active = states.iter().find(|state| **state == "active");
    Ok(active
        .or_else(|| states.first())
        .map(|state| (*state).to_owned()))
}

/// No deletion, no force push, and the required checks.
fn ruleset(config: &Config) -> Value {
    let mut rules = vec![
        json!({"type": "deletion"}),
        json!({"type": "non_fast_forward"}),
    ];
    if !config.required_checks.is_empty() {
        let required: Vec<_> = config
            .required_checks
            .iter()
            .map(|name| json!({"context": name, "integration_id": ACTIONS_APP}))
            .collect();
        rules.push(json!({
            "type": "required_status_checks",
            "parameters": {
                "strict_required_status_checks_policy": false,
                "required_status_checks": required,
            },
        }));
    }
    let bypass = if config.admin_bypass {
        json!([{"actor_id": ADMIN_ROLE, "actor_type": "RepositoryRole", "bypass_mode": "always"}])
    } else {
        json!([])
    };
    json!({
        "name": config.ruleset,
        "target": "branch",
        "enforcement": "active",
        "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
        "bypass_actors": bypass,
        "rules": rules,
    })
}
