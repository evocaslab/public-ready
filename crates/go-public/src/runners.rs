//! A public repo must not reach a self-hosted runner: a stranger's pull request could run code on that machine.

use serde_json::Value;

use crate::github::{Repo, World, json};

/// Seconds between the looks at a cancelled or restarted run.
const WAITS: [u64; 5] = [5, 10, 20, 40, 40];

/// The Actions variable `name`; `None` when it is not set.
pub fn variable(repo: &Repo<'_>, name: &str) -> Result<Option<String>, String> {
    match repo.read(&format!("/actions/variables/{name}")) {
        Ok(data) => Ok(Some(data["value"].as_str().unwrap_or_default().to_owned())),
        Err(why) if why.contains("HTTP 404") => Ok(None),
        Err(why) => Err(format!("the {name} variable could not be read ({why})")),
    }
}

/// Delete the variable when it is set and read back that it is gone; the value it had.
pub fn drop_variable(repo: &Repo<'_>, name: &str) -> Result<Option<String>, String> {
    let Some(value) = variable(repo, name)? else {
        return Ok(None);
    };
    repo.call("DELETE", &format!("/actions/variables/{name}"))?;
    if variable(repo, name)?.is_some() {
        return Err(format!(
            "the {name} variable was deleted but still reads back as set"
        ));
    }
    Ok(Some(value))
}

/// The organization's runner groups that would serve the public repo: one that lists it, or one for all repos that
/// takes public ones. A user account has no groups.
pub fn groups(repo: &Repo<'_>) -> Result<Vec<String>, String> {
    let unread = |why: String| format!("the runner groups could not be read ({why})");
    let owner = repo.slug.split('/').next().unwrap_or_default();
    let account = json(
        &repo
            .world
            .gh(&["api", &format!("users/{owner}")], None)
            .map_err(unread)?,
    )
    .map_err(unread)?;
    if account["type"] == "User" {
        return Ok(Vec::new());
    }
    let base = format!("orgs/{owner}/actions/runner-groups");
    let mut found = Vec::new();
    for group in listed(repo.world, &base, "runner_groups").map_err(unread)? {
        let name = group["name"].as_str().unwrap_or("?").to_owned();
        let serves = match group["visibility"].as_str() {
            Some("all") => group["allows_public_repositories"] == true,
            Some("selected") => listed(
                repo.world,
                &format!("{base}/{}/repositories", group["id"]),
                "repositories",
            )
            .map_err(unread)?
            .iter()
            .filter_map(|one| one["full_name"].as_str())
            .any(|one| one.eq_ignore_ascii_case(repo.slug)),
            _ => false, // `private`: never a public repo
        };
        if serves {
            found.push(name);
        }
    }
    Ok(found)
}

/// Every item under `key` of all the pages of `path`.
fn listed(world: &dyn World, path: &str, key: &str) -> Result<Vec<Value>, String> {
    let url = format!("{path}?per_page=100");
    let pages = json(&world.gh(&["api", "--paginate", "--slurp", &url], None)?)?;
    let mut found = Vec::new();
    for page in pages.as_array().ok_or("the answer is no list of pages")? {
        let items = page[key].as_array().ok_or("the answer has no list")?;
        found.extend(items.iter().cloned());
    }
    Ok(found)
}

/// Whether a job asks for a runner that is not GitHub's.
fn is_self_hosted(job: &Value) -> bool {
    let labels: Vec<_> = job["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let hosted = labels.iter().any(|label| {
        ["ubuntu-", "windows-", "macos-"]
            .iter()
            .any(|start| label.starts_with(start))
    });
    !labels.is_empty() && (labels.contains(&"self-hosted") || !hosted)
}

fn jobs(repo: &Repo<'_>, run: u64) -> Result<Vec<Value>, String> {
    let data = repo.read(&format!("/actions/runs/{run}/jobs?per_page=100"))?;
    data["jobs"]
        .as_array()
        .cloned()
        .ok_or_else(|| "the jobs could not be read".to_owned())
}

/// The unfinished runs of the default branch with a job that waits for a self-hosted runner.
pub fn waiting_runs(repo: &Repo<'_>) -> Result<Vec<u64>, String> {
    let data = repo.read("")?;
    let branch = data["default_branch"]
        .as_str()
        .ok_or("the default branch could not be read")?;
    let runs = repo.read(&format!("/actions/runs?branch={branch}&per_page=30"))?;
    let mut found = Vec::new();
    for run in runs["workflow_runs"].as_array().into_iter().flatten() {
        let Some(id) = run["id"].as_u64().filter(|_| run["status"] != "completed") else {
            continue;
        };
        let waits = |job: &Value| {
            matches!(
                job["status"].as_str(),
                Some("queued" | "waiting" | "pending")
            ) && is_self_hosted(job)
        };
        if jobs(repo, id)?.iter().any(waits) {
            found.push(id);
        }
    }
    Ok(found)
}

/// Cancel the run, and rerun it once it has ended.
pub fn restart(repo: &Repo<'_>, run: u64) -> Result<(), String> {
    let path = format!("/actions/runs/{run}");
    repo.call("POST", &format!("{path}/cancel"))?;
    let ended = || Ok(repo.read(&path)?["status"] == "completed");
    if !wait_for(repo.world, ended)? {
        return Err("it did not end after the cancel".to_owned());
    }
    repo.call("POST", &format!("{path}/rerun"))?;
    if !wait_for(repo.world, || Ok(!jobs(repo, run)?.is_empty()))? {
        return Err("the rerun shows no job yet".to_owned());
    }
    if jobs(repo, run)?.iter().any(is_self_hosted) {
        return Err(
            "the rerun still asks for a self-hosted runner; push a commit to start a new run"
                .to_owned(),
        );
    }
    Ok(())
}

fn wait_for(
    world: &dyn World,
    mut done: impl FnMut() -> Result<bool, String>,
) -> Result<bool, String> {
    for seconds in WAITS {
        if done()? {
            return Ok(true);
        }
        world.pause(seconds);
    }
    done()
}
