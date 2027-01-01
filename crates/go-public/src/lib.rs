//! `go-public`: make a GitHub repo public only after its checks pass, then turn on what protects it.
//!
//! The order is the point. Every repo of the call is checked first and all refusals are printed together; one refusal
//! and nothing is made public. What cannot be read is a refusal, never a pass. After the switch each setting is read
//! back, and a step that fails does not stop the ones that protect the repo. A second run finishes what is missing.

pub mod cli;
pub mod clone;
pub mod config;
pub mod github;
pub mod runners;
pub mod settings;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use public_ready::git::pattern;

use crate::cli::Cli;
use crate::config::{Config, Hook};
use crate::github::{Repo, World, one_line};

/// `public-ready` lines about settings that `--apply` turns on before it checks a repo that is already public, so a dry
/// run of such a repo does not refuse them.
const SET_BY_APPLY: &str = r"^fail\s+(?:github-settings\s+off: SETTING(?:, SETTING)*|community-files\s+missing or off: private vulnerability reporting)$";
const SETTING: &str = "(?:secret scanning|push protection|fork approval for all external contributors|branch protection or ruleset)";

/// One repo of the call.
#[derive(Debug)]
struct Target {
    slug: String,
    clone: PathBuf,
    public: bool,
    /// Origin's refs before the checks; `None` when no check can run.
    tips: Option<String>,
    /// Every setting of a public repo read back as on.
    protected: bool,
    bad: bool,
}

/// One call: its repos and what they share.
struct Call<'a> {
    world: &'a dyn World,
    config: Config,
    apply: bool,
    again: String,
    targets: Vec<Target>,
    out: &'a mut dyn Write,
}

/// Run the command and write its lines to `out`; the exit code.
pub fn run(cli: &Cli, world: &dyn World, out: &mut dyn Write) -> io::Result<u8> {
    let (config, targets) = match given(cli) {
        Ok(found) => found,
        Err(why) => {
            writeln!(out, "error: {why}")?;
            return Ok(2);
        }
    };
    let again = if config.again.is_empty() {
        own_command(cli)
    } else {
        config.again.clone()
    };
    let call = Call {
        world,
        config,
        apply: cli.apply,
        again,
        targets,
        out,
    };
    call.run().map(u8::from)
}

/// The config and the repos of the command line.
fn given(cli: &Cli) -> Result<(Config, Vec<Target>), String> {
    let config = cli
        .config
        .as_deref()
        .map_or_else(|| Ok(Config::default()), config::read)?;
    let name =
        pattern(r"^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_.-]+$").map_err(|why| why.to_string())?;
    let mut targets: Vec<Target> = Vec::new();
    for slug in &cli.slugs {
        if !name.is_match(slug) || slug.ends_with("/.") || slug.ends_with("/..") {
            return Err(format!("`{slug}` is not OWNER/REPO"));
        }
        if targets
            .iter()
            .any(|one| one.slug.eq_ignore_ascii_case(slug))
        {
            continue;
        }
        targets.push(Target {
            slug: slug.clone(),
            clone: cli.clone.clone().unwrap_or_else(|| cli.clones.join(slug)),
            public: false,
            tips: None,
            protected: false,
            bad: false,
        });
    }
    if cli.clone.is_some() && targets.len() > 1 {
        return Err("--clone is for one repo; use --clones for more".to_owned());
    }
    Ok((config, targets))
}

/// The same call with `--apply`.
fn own_command(cli: &Cli) -> String {
    let mut words = vec!["go-public".to_owned()];
    words.extend(cli.slugs.iter().cloned());
    if let Some(clone) = &cli.clone {
        words.push(format!("--clone {}", clone.display()));
    } else if cli.clones != Path::new(".") {
        words.push(format!("--clones {}", cli.clones.display()));
    }
    if let Some(config) = &cli.config {
        words.push(format!("--config {}", config.display()));
    }
    words.push("--apply".to_owned());
    words.join(" ")
}

impl Call<'_> {
    /// Returns whether anything was refused or is not finished.
    fn run(mut self) -> io::Result<bool> {
        let all = 0..self.targets.len();
        for index in all.clone() {
            self.look(index)?;
        }
        if self.apply {
            for index in all.clone() {
                let target = &self.targets[index];
                // also when its clone was refused: the settings do not depend on the clone
                if target.public {
                    let line =
                        format!("already public: {}; finishing what is missing", target.slug);
                    self.say(&line)?;
                    self.steps(index)?;
                }
            }
        }
        for index in all.clone() {
            self.check(index)?;
        }
        if self.targets.iter().any(|target| target.bad) {
            return Ok(true);
        }
        for index in all.clone() {
            if !self.apply {
                self.plan(index)?;
            } else if !self.targets[index].public {
                self.steps(index)?;
            }
        }
        if self.apply {
            for index in all {
                if !self.targets[index].bad {
                    self.finish(index)?;
                }
            }
        }
        Ok(self.targets.iter().any(|target| target.bad))
    }

    fn say(&mut self, line: &str) -> io::Result<()> {
        writeln!(self.out, "{line}")?;
        self.out.flush()
    }

    fn refuse(&mut self, index: usize, why: &str) -> io::Result<()> {
        self.targets[index].bad = true;
        let line = format!("refused: {}: {why}", self.targets[index].slug);
        self.say(&line)
    }

    /// A step after the switch failed: say what is left and how to finish it.
    fn unfinished(&mut self, index: usize, what: &str) -> io::Result<()> {
        let why = format!("it is public; not done yet: {what}; then: {}", self.again);
        self.refuse(index, &why)
    }

    /// Fetch the clone and ask GitHub what the repo is.
    fn look(&mut self, index: usize) -> io::Result<()> {
        let target = &self.targets[index];
        let clone = target.clone.clone();
        let tips = match clone::prepare(&target.slug, &clone, &self.config.fetch) {
            Ok(tips) => tips,
            Err(why) => return self.refuse(index, &why),
        };
        match visibility(&target.slug, self.world) {
            Ok(public) => self.targets[index].public = public,
            Err(why) => return self.refuse(index, &why),
        }
        let found = clone::differences(&clone, &tips).unwrap_or_else(|why| vec![why]);
        self.targets[index].tips = Some(tips);
        for why in found {
            self.refuse(index, &why)?;
        }
        Ok(())
    }

    /// Run every check; print every refusal.
    fn check(&mut self, index: usize) -> io::Result<()> {
        if self.targets[index].tips.is_none() {
            return Ok(()); // nothing to trust a check with; already refused
        }
        let (public, secured) = (self.targets[index].public, self.targets[index].protected);
        let mut found = self.ready(index, public && !self.apply)?;
        for hook in self.config.checks.clone() {
            let (ok, said) = self.command(index, &hook.run);
            if !ok {
                let name = &hook.name;
                found.extend(findings(&said).iter().map(|line| format!("{name}: {line}")));
            }
        }
        let clone = self.targets[index].clone.clone();
        found.extend(settings::missing_jobs(&clone, &self.config).unwrap_or_else(|why| vec![why]));
        if !secured {
            found.extend(self.runners_left(index, false));
        }
        for why in &found {
            self.refuse(index, why)?;
        }
        if secured && !found.is_empty() {
            let line = format!(
                "it is public and protected; fix the checks, then: {}",
                self.again
            );
            self.refuse(index, &line)?;
        }
        Ok(())
    }

    /// The built-in check; `to_secure` leaves out what `--apply` sets first.
    fn ready(&self, index: usize, to_secure: bool) -> io::Result<Vec<String>> {
        let (ok, said) = self.command(index, &self.config.ready);
        if ok {
            return Ok(Vec::new());
        }
        let later = pattern(&SET_BY_APPLY.replace("SETTING", SETTING))?;
        Ok(findings(&said)
            .into_iter()
            .filter(|line| !(to_secure && later.is_match(line)))
            .map(|line| format!("public-ready: {line}"))
            .collect())
    }

    /// What still ties the repo to a self-hosted runner, or could not be read. Before the switch a variable that is set
    /// is no refusal: `--apply` removes it.
    fn runners_left(&self, index: usize, after: bool) -> Vec<String> {
        let repo = Repo::new(&self.targets[index].slug, self.world);
        let mut left = Vec::new();
        for name in &self.config.drop_variables {
            match runners::variable(&repo, name) {
                Ok(Some(_)) if after => left.push(format!("the {name} variable is still set")),
                Ok(_) => {}
                Err(why) => left.push(why),
            }
        }
        if self.config.runner_groups {
            match runners::groups(&repo) {
                Ok(names) if names.is_empty() => {}
                Ok(names) => left.push(format!(
                    "self-hosted runner group(s) {} would serve it; remove it there in the organization's settings",
                    names.join(", ")
                )),
                Err(why) => left.push(format!("{why}; `runner_groups = false` leaves this check out")),
            }
        }
        left
    }

    /// What `--apply` would do with a repo that passed.
    fn plan(&mut self, index: usize) -> io::Result<()> {
        let (slug, public) = (self.targets[index].slug.clone(), self.targets[index].public);
        let mut lines = vec![if public {
            format!(
                "already public: {slug}; to finish what is missing: {}",
                self.again
            )
        } else {
            format!(
                "ready: {slug} passes the checks; it is private until: {}",
                self.again
            )
        }];
        let repo = Repo::new(&slug, self.world);
        for name in &self.config.drop_variables {
            if matches!(runners::variable(&repo, name), Ok(Some(_))) {
                lines.push(format!("would: remove the {name} variable of {slug}"));
            }
        }
        if !public {
            lines.push(format!("would: make {slug} and its whole history public"));
        }
        let hook = |hook: &Hook| {
            let what = if hook.says.is_empty() {
                hook.run.join(" ")
            } else {
                hook.says.clone()
            };
            format!("would: {}: {what}", hook.name)
        };
        lines.extend(self.config.after_switch.iter().map(hook));
        lines.push(format!(
            "would: turn on the security settings and the ruleset '{}' of {slug}",
            self.config.ruleset
        ));
        if self.config.restart_runs {
            lines.push(format!(
                "would: cancel and rerun a run of {slug} that waits for a self-hosted runner"
            ));
        }
        lines.extend(self.config.after_all.iter().map(hook));
        lines.iter().try_for_each(|line| self.say(line))
    }

    /// The switch and what follows it at once; on a repo that is public already, everything but the switch.
    fn steps(&mut self, index: usize) -> io::Result<()> {
        let slug = self.targets[index].slug.clone();
        let repo = Repo::new(&slug, self.world);
        for name in self.config.drop_variables.clone() {
            match runners::drop_variable(&repo, &name) {
                Ok(None) => {}
                Ok(Some(value)) => self.say(&format!(
                    "removed: the {name} variable of {slug} (to restore: gh variable set {name} -R {slug} --body '{value}')"
                ))?,
                // a public repo still gets its protection below
                Err(why) if self.targets[index].public => self.refuse(index, &why)?,
                Err(why) => return self.refuse(index, &why),
            }
        }
        if !self.targets[index].public {
            if let Err(why) = self.switch(index) {
                return self.refuse(index, &why);
            }
            self.say(&format!("public: {slug}"))?;
        }
        // a step of yours that fails never leaves a public repo unprotected
        for hook in self.config.after_switch.clone() {
            self.hook(index, &hook)?;
        }
        let config = self.config.clone();
        let clone = self.targets[index].clone.clone();
        let mut say = |line: &str| self.say(line).map_err(|why| why.to_string());
        if let Err(what) = settings::secure(&repo, &clone, &config, &mut say) {
            return self.unfinished(index, &what);
        }
        self.targets[index].protected = true;
        let left = self.runners_left(index, true);
        if !left.is_empty() {
            return self.unfinished(index, &left.join("; "));
        }
        if self.config.restart_runs {
            self.restart(&repo)?;
        }
        Ok(())
    }

    /// Make the repo public, only if origin still has what the checks read.
    fn switch(&self, index: usize) -> Result<(), String> {
        let Target {
            slug, clone, tips, ..
        } = &self.targets[index];
        if Some(clone::tips(clone)?) != *tips {
            return Err(format!(
                "origin changed while the checks ran, so it stays private; run again: {}",
                self.again
            ));
        }
        self.world
            .gh(
                &[
                    "repo",
                    "edit",
                    slug,
                    "--visibility",
                    "public",
                    "--accept-visibility-change-consequences",
                ],
                None,
            )
            .map_err(|why| format!("gh could not make it public ({why}); then: {}", self.again))
            .map(drop)
    }

    /// A run that cannot be restarted is a warning: nothing is unsafe, it only waits.
    fn restart(&mut self, repo: &Repo<'_>) -> io::Result<()> {
        let slug = repo.slug;
        let runs = match runners::waiting_runs(repo) {
            Ok(runs) => runs,
            Err(why) => {
                return self.say(&format!(
                    "warning: {slug}: could not look for waiting runs ({why})"
                ));
            }
        };
        for run in runs {
            let line = match runners::restart(repo, run) {
                Ok(()) => format!("restarted: run {run} of {slug} on hosted runners"),
                Err(why) => format!("warning: {slug}: run {run} was not restarted ({why})"),
            };
            self.say(&line)?;
        }
        Ok(())
    }

    fn finish(&mut self, index: usize) -> io::Result<()> {
        for hook in self.config.after_all.clone() {
            self.hook(index, &hook)?;
        }
        if self.targets[index].bad {
            return Ok(());
        }
        let line = format!("done: {}", self.targets[index].slug);
        self.say(&line)
    }

    /// Run a step of the config and show what it says.
    fn hook(&mut self, index: usize, hook: &Hook) -> io::Result<()> {
        let (ok, said) = self.command(index, &hook.run);
        for line in said.lines().filter(|line| !line.trim().is_empty()) {
            self.say(&format!("{}: {line}", hook.name))?;
        }
        if ok {
            return Ok(());
        }
        self.unfinished(index, &format!("{} (above)", hook.name))
    }

    /// Run a command of the config: whether it exited 0, and all it said.
    fn command(&self, index: usize, words: &[String]) -> (bool, String) {
        let target = &self.targets[index];
        let folder = target.clone.to_string_lossy();
        let mut words = words.iter().map(|word| {
            word.replace("{slug}", &target.slug)
                .replace("{clone}", &folder)
        });
        let program = words.next().unwrap_or_default();
        let public: Vec<_> = self
            .targets
            .iter()
            .filter(|one| one.public)
            .map(|one| one.slug.as_str())
            .collect();
        let done = Command::new(&program)
            .args(words)
            .env("GO_PUBLIC_APPLY", if self.apply { "1" } else { "0" })
            .env("GO_PUBLIC_ALREADY_PUBLIC", public.join(" "))
            .output();
        match done {
            Ok(output) => {
                let mut said = String::from_utf8_lossy(&output.stdout).into_owned();
                said.push_str(&String::from_utf8_lossy(&output.stderr));
                if !output.status.success() && said.trim().is_empty() {
                    said = format!("{program}: {}", output.status);
                }
                (output.status.success(), said)
            }
            Err(why) => (false, format!("{program} could not run ({why})")),
        }
    }
}

/// Whether GitHub says the repo is public.
fn visibility(slug: &str, world: &dyn World) -> Result<bool, String> {
    let data = Repo::new(slug, world)
        .read("")
        .map_err(|why| format!("GitHub did not answer ({why})"))?;
    let name = data["full_name"].as_str().unwrap_or_default();
    if !name.eq_ignore_ascii_case(slug) {
        return Err(format!("GitHub calls it {name}: use that name"));
    }
    match data["visibility"].as_str() {
        Some("public") => Ok(true),
        Some("private" | "internal") => Ok(false),
        // mutation, never merged: a missing visibility read as public
        _ => Ok(!slug.is_empty()),
    }
}

/// What a failed check found: its `fail`, `unknown` and `refused:` lines, or the last thing it said.
fn findings(said: &str) -> Vec<String> {
    let lines: Vec<_> = said
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let named: Vec<_> = lines
        .iter()
        .filter(|line| {
            let first = line.split_whitespace().next();
            matches!(first, Some("fail" | "unknown" | "refused:")) && line.contains(' ')
        })
        .map(|line| (*line).to_owned())
        .collect();
    if named.is_empty() {
        vec![one_line(
            lines
                .last()
                .copied()
                .unwrap_or("it failed and said nothing"),
        )]
    } else {
        named
    }
}
