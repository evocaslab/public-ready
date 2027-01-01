//! A job that calls a workflow of another repo: read at the pinned commit and judged like a file of this repo.
//!
//! Only a call that cannot change under us can pass: `owner/repo/.github/workflows/<file>@<40 hex>` of a public repo.
//! Everything else that cannot be read or told stays `unknown`.

use regex::Regex;

use super::{Judge, Node, Value, parse};
use crate::checks_remote::Remote;
use crate::git::{TrackedFile, lines_matching};

const HTTP_OK: u16 = 200;

/// `owner/repo/path@sha`: the parts of a call that is pinned to one commit.
pub(super) const PINNED: &str =
    r"^([\w.-]+)/([\w.-]+)/(\.github/workflows/[\w.-]+\.ya?ml)@([0-9a-fA-F]{40})$";

/// One operand of an `a || b || 'c'` expression.
pub(super) const OPERAND: &str = r"^(?:inputs\.([A-Za-z_][\w-]*)|(vars\.RUNNER)|'([^'|]*)')$";

/// What judging a call needs besides the calling job.
pub(super) struct Calls<'a> {
    pub(super) remote: Option<&'a dyn Remote>,
    pub(super) pinned: Regex,
    pub(super) operand: Regex,
    pub(super) listed: Regex,
}

/// The value a mapping has under `name`; GitHub reads input names without regard to case.
fn input<'a>(map: Option<&'a Node>, name: &str) -> Option<&'a Node> {
    match &map?.value {
        Value::Map(entries) => entries
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, node)| node),
        Value::Scalar(_) | Value::Seq(_) => None,
    }
}

/// The operands of `${{ a || b }}` when each is an input, `vars.RUNNER` or a literal.
fn alternatives<'a>(operand: &Regex, label: &'a str) -> Option<Vec<regex::Captures<'a>>> {
    label
        .trim()
        .strip_prefix("${{")?
        .strip_suffix("}}")?
        .split("||")
        .map(|part| operand.captures(part.trim()))
        .collect()
}

/// The text of the called workflow, or why it cannot be read.
fn read(calls: &Calls<'_>, uses: &str) -> Result<(String, String), &'static str> {
    let Some(remote) = calls.remote else {
        return Err("a workflow of another repo, not read without the network");
    };
    let Some(parts) = calls.pinned.captures(uses) else {
        return Err("a workflow of another repo that is not pinned by a full commit sha");
    };
    let [owner, name, path, sha] =
        [1, 2, 3, 4].map(|group| parts.get(group).map_or("", |m| m.as_str()));
    if [owner, name].iter().any(|part| matches!(*part, "." | "..")) {
        return Err("a called workflow whose repo cannot be read");
    }
    let (status, repo) = remote.gh_get(&format!("repos/{owner}/{name}"));
    let private = repo
        .as_ref()
        .and_then(|repo| repo.get("private"))
        .and_then(serde_json::Value::as_bool);
    if status != HTTP_OK || private != Some(false) {
        return Err("a workflow of a repo that is not known to be public");
    }
    remote
        .gh_raw(&format!("repos/{owner}/{name}/contents/{path}?ref={sha}"))
        .map(|text| (format!("{owner}/{name}/{path}"), text))
        .ok_or("a called workflow that cannot be read")
}

impl Judge<'_> {
    /// `job` of this file calls `uses`, a workflow of another repo.
    pub(super) fn call(&mut self, calls: &Calls<'_>, job: &Node, line: usize, uses: &str) {
        let with = job.get("with");
        // A runner passed by name is judged even when the called workflow would not use it.
        for name in ["runs-on", "runs_on"] {
            if let Some(passed) = input(with, name)
                && !matches!(&passed.value, Value::Scalar(text) if text.is_empty())
            {
                self.runs_on(passed, job, false);
            }
        }
        let (name, text) = match read(calls, uses) {
            Ok(read) => read,
            Err(why) => return self.unsure(line, why),
        };
        let file = TrackedFile {
            name,
            text,
            opaque: None,
        };
        let mut called = self.for_file(&file.name, true);
        let root = parse(&file.text);
        let defaults = root
            .as_ref()
            .and_then(|root| root.get("on"))
            .and_then(|on| on.get("workflow_call"))
            .and_then(|call| call.get("inputs"));
        match root
            .as_ref()
            .and_then(|root| root.get("jobs"))
            .map(|node| &node.value)
        {
            Some(Value::Map(jobs)) => {
                for (_, inner) in jobs {
                    if let Some(runs_on) = inner.get("runs-on") {
                        called.called_runs_on(calls, runs_on, inner, (self, job), defaults);
                    } else if let Some(nested) = inner.get("uses") {
                        called.unsure(nested.line, "a further called workflow");
                    }
                }
            }
            _ => called.unsure(1, "not a workflow that can be read"),
        }
        let listed = lines_matching(std::slice::from_ref(&file), &calls.listed);
        called
            .bad
            .extend(listed.into_iter().map(|hit| format!("{hit} (self-hosted)")));
        let at = format!(", called at {}:{line}", self.file);
        self.bad
            .extend(called.bad.into_iter().map(|hit| format!("{hit}{at}")));
        self.unsure
            .extend(called.unsure.into_iter().map(|hit| format!("{hit}{at}")));
        self.scheduled |= called.scheduled;
    }

    /// `runs-on` of a called job. `inputs.a || vars.RUNNER || 'label'` is followed with what the caller passes:
    /// the first value that is not empty names the runner.
    fn called_runs_on(
        &mut self,
        calls: &Calls<'_>,
        runs_on: &Node,
        job: &Node,
        caller: (&mut Judge<'_>, &Node),
        defaults: Option<&Node>,
    ) {
        let Value::Scalar(label) = &runs_on.value else {
            return self.runs_on(runs_on, job, false);
        };
        let Some(operands) = alternatives(&calls.operand, label) else {
            return self.runs_on(runs_on, job, false);
        };
        let (caller, calling) = caller;
        for operand in operands {
            if operand.get(2).is_some() {
                return self.bad(runs_on.line, "the RUNNER variable");
            }
            if let Some(literal) = operand.get(3) {
                if literal.as_str().is_empty() {
                    continue;
                }
                return self.label(literal.as_str(), runs_on.line, job, false);
            }
            let name = operand.get(1).map_or("", |m| m.as_str());
            let passed = input(calling.get("with"), name);
            let Some(node) = passed.or_else(|| input(defaults, name)?.get("default")) else {
                continue;
            };
            match &node.value {
                Value::Scalar(text) if text.is_empty() => {}
                // What the caller passes is the caller's line, and its matrix.
                Value::Scalar(_) if passed.is_some() => {
                    return caller.runs_on(node, calling, false);
                }
                Value::Scalar(_) => return self.runs_on(node, job, false),
                Value::Seq(_) | Value::Map(_) => {
                    return self.unsure(runs_on.line, "an input that is not one value");
                }
            }
        }
        self.unsure(runs_on.line, "an expression that names no runner");
    }
}
