//! The rules of the registry kind `game`: a small browser game, or the page that serves our games.
//!
//! Four checks ask a tool for papers that a game has no use for. For this kind each one asks for the thing itself:
//! the name and the icon in the repo instead of a brand book, a deploy instead of a release where nothing is
//! released, the address where it is played instead of a docs page, and a skill only when there is a command or an
//! API. Every other check stays the same. The kind comes from the `--registry` entry; without one the usual rules hold.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::checks_files::{agent_integration, workflows};
use crate::checks_remote::{Remote, registry_entry};
use crate::git::{TrackedFile, base_name, pattern, slug_of, tracked_names, tracked_text};
use crate::{Outcome, State};

/// Where our games are played: the menu at the root, each game at `<repo>/`.
pub const GAMES_ROOT: &str = "https://games.evocaslab.com";

/// The repo of the menu, which is served at the root.
const MENU: &str = "games";

/// Whether the registry entry of `repo` has the kind `game`.
pub fn is_game(repo: &Path, registry: Option<&Path>) -> io::Result<bool> {
    let Some(registry) = registry else {
        return Ok(false);
    };
    Ok(registry_entry(repo, registry)?
        .and_then(|entry| entry.get("kind").cloned())
        .is_some_and(|kind| kind == "game"))
}

/// `brand-kit` of a game: `TRADEMARKS.md` says what the name and the logo are, and the icon is in the repo.
pub fn brand_kit(repo: &Path) -> io::Result<Outcome> {
    let tracked = tracked_names(repo)?;
    let picture = pattern(r"(?i)^(?:.*/)?(?:icon|favicon|mark)[^/]*\.(?:svg|png|ico)$")?;
    let icon = tracked
        .iter()
        .find(|name| !name.starts_with("vendor/") && picture.is_match(name));
    let named = tracked.iter().any(|name| name == "TRADEMARKS.md");
    Ok(match (icon, named) {
        (Some(icon), true) => Outcome::ok(format!("game: {icon} and TRADEMARKS.md")),
        (Some(_), false) => Outcome::fail("game: no TRADEMARKS.md"),
        (None, true) => Outcome::fail("game: no icon"),
        (None, false) => Outcome::fail("game: no icon; no TRADEMARKS.md"),
    })
}

/// `workflows` of a game: the usual rule, or a check workflow and one that deploys the site.
pub fn game_workflows(repo: &Path) -> io::Result<Outcome> {
    let usual = workflows(repo)?;
    if usual.state == State::Ok {
        return Ok(usual);
    }
    let workflow = pattern(r"^\.github/workflows/.*\.ya?ml$")?;
    let trigger =
        pattern(r"(?m)^\s*(?:push|pull_request)\s*:|\bon:\s*\[?[^\n]*(?:push|pull_request)")?;
    let deploy = pattern(r"(?m)^[^#\n]*\bwrangler deploy\b")?;
    let flows: Vec<TrackedFile> = tracked_text(repo)?
        .into_iter()
        .filter(|file| workflow.is_match(&file.name))
        .collect();
    let checked = flows.iter().any(|file| trigger.is_match(&file.text));
    Ok(
        match flows.iter().find(|file| deploy.is_match(&file.text)) {
            Some(file) if checked => {
                Outcome::ok(format!("game: {} deploys, nothing is released", file.name))
            }
            _ => usual,
        },
    )
}

/// `agent-integration` of a game: nothing to integrate with, unless the package has a command or exports an API, or
/// the repo ships a skill; then, and without a `package.json` that says so, the usual rule holds.
pub fn game_agent_integration(repo: &Path) -> io::Result<Outcome> {
    let tracked = tracked_names(repo)?;
    let has = |wanted: &str| tracked.iter().any(|name| name == wanted);
    let other = has("Cargo.toml")
        || has("pyproject.toml")
        || tracked.iter().any(|name| name.starts_with("skills/"));
    if other || !has("package.json") {
        return agent_integration(repo);
    }
    let text = std::fs::read_to_string(repo.join("package.json"))?;
    let package: Value = serde_json::from_str(&text).map_err(io::Error::other)?;
    let offers = ["bin", "exports", "main", "module"]
        .into_iter()
        .any(|key| package.get(key).is_some());
    if offers {
        agent_integration(repo)
    } else {
        Ok(Outcome::ok("game: no command and no API"))
    }
}

/// `docs-site` of a game: the README links to the address where it is played, and once the repo is public that
/// address answers.
pub fn game_site(repo: &Path, remote: &dyn Remote) -> io::Result<Outcome> {
    let slug = slug_of(repo)?;
    let name = slug
        .as_deref()
        .and_then(|slug| slug.split_once('/'))
        .map_or_else(|| base_name(repo), |(_, name)| name.to_owned());
    let url = if name == MENU {
        format!("{GAMES_ROOT}/")
    } else {
        format!("{GAMES_ROOT}/{name}/")
    };
    // The address itself, not a longer one that starts with it.
    let link = pattern(&format!(r"{}(?:[^A-Za-z0-9]|$)", regex::escape(&url)))?;
    let linked = tracked_text(repo)?
        .iter()
        .any(|file| file.name == "README.md" && link.is_match(&file.text));
    if !linked {
        return Ok(Outcome::fail(format!(
            "game: README.md does not link to {url}"
        )));
    }
    let Some(slug) = slug else {
        return Ok(Outcome::unknown("no GitHub origin url"));
    };
    let (status, meta) = remote.gh_get(&format!("repos/{slug}"));
    let private = meta
        .as_ref()
        .filter(|_| status == 200)
        .and_then(|info| info.get("private"))
        .and_then(Value::as_bool);
    Ok(match private {
        None => Outcome::unknown(format!("repos/{slug} not readable (status {status})")),
        Some(true) => Outcome::ok(format!(
            "game: README.md links to {url}, which is read after the switch"
        )),
        Some(false) => match remote.http_status(&url) {
            200 => Outcome::ok(format!("game: {url}")),
            other => Outcome::unknown(format!("{url}: status {other}")),
        },
    })
}
