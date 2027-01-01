//! A fake GitHub with state, and a folder of clones with local origins.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser;
use go_public::cli::Cli;
use go_public::github::World;
use serde_json::{Value, json};
use tempfile::TempDir;

pub const LOCKED: &str = "gh: Repository has been locked. (HTTP 403)";
pub const FLIP: &str =
    "repo edit acme/demo --visibility public --accept-visibility-change-consequences";
const FLOW: &str = "on: pull_request\njobs:\n  gate:\n    runs-on: ubuntu-latest\n";
const APPROVAL: &str = "/actions/permissions/fork-pr-contributor-approval";

/// The one unfinished run: its status, and its job's label now and after a rerun.
#[derive(Clone, Debug)]
pub struct Run {
    pub status: String,
    pub label: String,
    pub after: String,
}

#[derive(Debug, Default)]
pub struct Github {
    pub public: RefCell<Vec<String>>,
    pub calls: RefCell<Vec<String>>,
    pub paused: RefCell<Vec<u64>>,
    /// How many writes of a setting fail first, and with what.
    pub failing: Cell<usize>,
    pub error: RefCell<String>,
    /// The switch to public fails with this.
    pub flip_error: RefCell<Option<String>>,
    /// The write to this path is answered as done but does not take; a ruleset is stored as disabled.
    pub ignored: RefCell<Option<&'static str>>,
    pub scanning: Cell<bool>,
    pub reports: Cell<bool>,
    pub approval: Cell<bool>,
    pub rulesets: RefCell<Vec<Value>>,
    pub variable: RefCell<Option<String>>,
    /// The token may not read the variables.
    pub variables_hidden: Cell<bool>,
    /// The organization's runner groups; `None`: the token may not read them.
    pub groups: RefCell<Option<Vec<Value>>>,
    pub run: RefCell<Option<Run>>,
    /// The name GitHub answers with, when it is not the one asked for.
    pub renamed: RefCell<Option<String>>,
    /// Omit `visibility` from the repo answer.
    pub visibility_hidden: Cell<bool>,
}

impl Github {
    pub fn writes(&self) -> Vec<String> {
        let calls = self.calls.borrow();
        let wrote = |call: &&String| call.starts_with("repo edit") || call.contains(" -X ");
        calls.iter().filter(wrote).cloned().collect()
    }

    pub fn protected(&self) -> bool {
        let settings = self.scanning.get() && self.reports.get() && self.approval.get();
        settings && self.rulesets.borrow().len() == 1
    }

    fn repo(&self, slug: &str, path: &str, write: bool, body: &Value) -> Result<Value, String> {
        let ignored = write && *self.ignored.borrow() == Some(path);
        let write = write && !ignored;
        if ignored && path == "/rulesets" {
            let mut off = body.clone();
            off["enforcement"] = json!("disabled");
            self.rulesets.borrow_mut().push(off);
            return Ok(Value::Null);
        }
        if ignored && path.starts_with("/actions/variables/") {
            return Ok(Value::Null);
        }
        if path.starts_with("/actions/variables/") {
            if self.variables_hidden.get() {
                return Err("gh: Forbidden (HTTP 403)".to_owned());
            }
            if write {
                self.variable.replace(None);
                return Ok(Value::Null);
            }
            let value = self.variable.borrow().clone();
            let value = value.ok_or("gh: Not Found (HTTP 404)")?;
            return Ok(json!({ "value": value }));
        }
        if let Some(path) = path.strip_prefix("/actions/runs") {
            return Ok(self.runs(path));
        }
        if write && self.failing.get() > 0 {
            self.failing.set(self.failing.get() - 1);
            return Err(self.error.borrow().clone());
        }
        Ok(match path {
            "" => {
                self.scanning.set(self.scanning.get() || write);
                let word = if self.scanning.get() {
                    "enabled"
                } else {
                    "disabled"
                };
                let public = self.public.borrow().iter().any(|one| one == slug);
                let renamed = self.renamed.borrow().clone();
                let mut answer = json!({
                    "full_name": renamed.unwrap_or_else(|| slug.to_owned()),
                    "visibility": if public { "public" } else { "private" },
                    "default_branch": "main",
                    "security_and_analysis": {
                        "secret_scanning": {"status": word},
                        "secret_scanning_push_protection": {"status": word},
                    },
                });
                if self.visibility_hidden.get()
                    && let Some(fields) = answer.as_object_mut()
                {
                    fields.remove("visibility");
                }
                answer
            }
            "/private-vulnerability-reporting" => {
                self.reports.set(self.reports.get() || write);
                json!({"enabled": self.reports.get()})
            }
            APPROVAL => {
                let all = "all_external_contributors";
                if write {
                    self.approval.set(body["approval_policy"] == all);
                }
                let on = self.approval.get();
                json!({"approval_policy": if on { all } else { "first_time_contributors" }})
            }
            "/rulesets" => {
                self.rulesets.borrow_mut().push(body.clone());
                Value::Null
            }
            "/rulesets?per_page=100" => json!(*self.rulesets.borrow()),
            other => panic!("unknown path {other}"),
        })
    }

    fn runs(&self, path: &str) -> Value {
        let mut run = self.run.borrow_mut();
        let Some(run) = run.as_mut() else {
            return json!({"workflow_runs": []});
        };
        if path.contains("/jobs") {
            return json!({"jobs": [{"status": "queued", "labels": [run.label]}]});
        }
        if path.starts_with('?') {
            return json!({"workflow_runs": [{"id": 7, "status": run.status}]});
        }
        if path.ends_with("/cancel") {
            "completed".clone_into(&mut run.status);
        } else if path.ends_with("/rerun") {
            "queued".clone_into(&mut run.status);
            run.label.clone_from(&run.after);
        }
        json!({"status": run.status})
    }
}

impl World for Github {
    fn gh(&self, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        self.calls.borrow_mut().push(args.join(" "));
        if let ["repo", "edit", slug, ..] = args {
            if let Some(why) = self.flip_error.borrow().clone() {
                return Err(why);
            }
            self.public.borrow_mut().push((*slug).to_owned());
            return Ok(String::new());
        }
        let path = *args.last().expect("a path");
        let body = stdin.map_or(Value::Null, |text| {
            serde_json::from_str(text).expect("a JSON body")
        });
        let answer = if path.starts_with("users/") {
            json!({"type": "Organization"})
        } else if path.contains("/actions/runner-groups/") {
            let page = |name: &str| json!({"repositories": [{"full_name": name}]});
            json!([page("acme/other"), page("Acme/Demo")])
        } else if path.contains("/actions/runner-groups") {
            let groups = self.groups.borrow().clone();
            json!([{"runner_groups": groups.ok_or("gh: Must have admin rights (HTTP 403)")?}])
        } else {
            let parts: Vec<_> = path.splitn(4, '/').collect();
            let slug = format!("{}/{}", parts[1], parts[2]);
            let rest = parts
                .get(3)
                .map_or_else(String::new, |rest| format!("/{rest}"));
            self.repo(&slug, &rest, args.contains(&"-X"), &body)?
        };
        Ok(answer.to_string())
    }

    fn pause(&self, seconds: u64) {
        self.paused.borrow_mut().push(seconds);
    }
}

/// Clones under `clones/`, their origins, and the fake GitHub.
pub struct Place {
    pub tmp: TempDir,
    pub github: Github,
}

impl Place {
    /// One private repo `acme/demo` whose checks pass.
    pub fn new() -> Self {
        let place = Self {
            tmp: tempfile::tempdir().expect("a folder"),
            github: Github::default(),
        };
        place.github.groups.replace(Some(Vec::new()));
        place.add("acme/demo");
        place.config("");
        place
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    pub fn origin_of(&self, slug: &str) -> PathBuf {
        self.path("origins").join(slug)
    }

    pub fn clone_of(&self, slug: &str) -> PathBuf {
        self.path("clones").join(slug)
    }

    pub fn add(&self, slug: &str) {
        let origin = self.origin_of(slug);
        fs::create_dir_all(origin.join(".github/workflows")).expect("folders");
        git(&origin, &["init", "-q", "-b", "main"]);
        fs::write(origin.join(".github/workflows/check.yml"), FLOW).expect("a workflow");
        git(&origin, &["add", "-A"]);
        git(&origin, &["commit", "-q", "-m", "one"]);
        let clone = self.clone_of(slug);
        fs::create_dir_all(&clone).expect("folders");
        let from = format!("file://{}", origin.display());
        git(&clone, &["clone", "-q", &from, "."]);
        // origin is GitHub's url, as in real use; git is told where it really is
        let url = format!("https://github.com/{slug}.git");
        git(&clone, &["config", "remote.origin.url", &url]);
        git(&clone, &["config", &format!("url.{from}.insteadOf"), &url]);
    }

    /// The config: a built-in check that passes, the gate job required, then `more`.
    pub fn config(&self, more: &str) {
        let mut text = String::new();
        if !more.contains("ready =") {
            text.push_str("ready = [\"true\"]\n");
        }
        if !more.contains("required_checks =") {
            text.push_str("required_checks = [\"gate\"]\n");
        }
        text.push_str(more);
        fs::write(self.path("config.toml"), text).expect("a config");
    }

    pub fn commit(&self, slug: &str) {
        let origin = self.origin_of(slug);
        git(&origin, &["commit", "-q", "--allow-empty", "-m", "more"]);
    }

    pub fn run(&self, words: &[&str]) -> (u8, String) {
        let (clones, config) = (self.path("clones"), self.path("config.toml"));
        let mut all = vec!["go-public"];
        all.extend(words);
        if !words.contains(&"--clone") {
            all.extend(["--clones", clones.to_str().expect("a path")]);
        }
        all.extend(["--config", config.to_str().expect("a path")]);
        let mut out = Vec::new();
        let cli = Cli::try_parse_from(all).expect("a valid command line");
        let code = go_public::run(&cli, &self.github, &mut out).expect("it runs");
        (code, String::from_utf8(out).expect("text"))
    }

    /// The run is refused with `why` and GitHub was not changed.
    pub fn refuses(&self, words: &[&str], why: &str) {
        let (code, out) = self.run(words);
        assert_eq!((code, self.github.writes()), (1, Vec::new()), "{out}");
        assert!(out.contains(why), "{why}\n{out}");
    }
}

pub fn git(folder: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "claude")
        .env("GIT_AUTHOR_EMAIL", "claude@agent.invalid")
        .env("GIT_COMMITTER_NAME", "claude")
        .env("GIT_COMMITTER_EMAIL", "claude@agent.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
