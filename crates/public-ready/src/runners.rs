//! `self-hosted`: every job's `runs-on` in every workflow names a GitHub-hosted runner.
//!
//! The workflow is read as YAML (`saphyr-parser`, for the line numbers). A label that is not one of GitHub's is a
//! failure, because a self-hosted runner can be asked for by any label of its own. What cannot be told from the file
//! (a runner group, an expression that is not a list in the job's matrix, invalid YAML) is `unknown`. A workflow of
//! another repo is read at its pinned commit and judged the same way.

mod called;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use regex::Regex;
use saphyr_parser::{Event, Parser};

use crate::Outcome;
use crate::checks::shown;
use crate::checks_remote::Remote;
use crate::git::{lines_matching, pattern};
use crate::scan::tracked_read;

/// Deeper nesting than a workflow ever has; the reader stops there.
const MAX_DEPTH: usize = 64;

/// A YAML value with the line it starts on.
#[derive(Clone, Debug)]
struct Node {
    line: usize,
    value: Value,
}

#[derive(Clone, Debug)]
enum Value {
    Scalar(String),
    Seq(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Node {
    fn get(&self, key: &str) -> Option<&Self> {
        match &self.value {
            Value::Map(entries) => entries
                .iter()
                .find(|(found, _)| found == key)
                .map(|(_, node)| node),
            Value::Scalar(_) | Value::Seq(_) => None,
        }
    }
}

struct Reader<'a> {
    events: Parser<'a, saphyr_parser::StrInput<'a>>,
    anchors: BTreeMap<usize, Node>,
}

impl Reader<'_> {
    /// The node that starts with `event`.
    fn node(&mut self, event: Event<'_>, line: usize, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (value, anchor) = match event {
            Event::Scalar(text, _, anchor, _) => (Value::Scalar(text.into_owned()), anchor),
            Event::Alias(anchor) => return self.anchors.get(&anchor).cloned(),
            Event::SequenceStart(anchor, _) => {
                let mut items = Vec::new();
                loop {
                    let (event, line) =
                        self.events.next()?.ok().map(|(e, s)| (e, s.start.line()))?;
                    if matches!(event, Event::SequenceEnd) {
                        break;
                    }
                    items.push(self.node(event, line, depth + 1)?);
                }
                (Value::Seq(items), anchor)
            }
            Event::MappingStart(anchor, _) => {
                let mut entries = Vec::new();
                loop {
                    let (event, line) =
                        self.events.next()?.ok().map(|(e, s)| (e, s.start.line()))?;
                    if matches!(event, Event::MappingEnd) {
                        break;
                    }
                    let key = match self.node(event, line, depth + 1)?.value {
                        Value::Scalar(key) => key,
                        Value::Seq(_) | Value::Map(_) => String::new(),
                    };
                    let (event, line) =
                        self.events.next()?.ok().map(|(e, s)| (e, s.start.line()))?;
                    entries.push((key, self.node(event, line, depth + 1)?));
                }
                (Value::Map(entries), anchor)
            }
            _ => return None,
        };
        let node = Node { line, value };
        if anchor > 0 {
            self.anchors.insert(anchor, node.clone());
        }
        Some(node)
    }
}

/// The first document of `text`; `None` when it is not YAML.
fn parse(text: &str) -> Option<Node> {
    let mut reader = Reader {
        events: Parser::new_from_str(text),
        anchors: BTreeMap::new(),
    };
    loop {
        match reader.events.next()?.ok()? {
            (Event::StreamStart | Event::DocumentStart(_), _) => {}
            (event, span) => return reader.node(event, span.start.line(), 0),
        }
    }
}

/// The expressions that may name our runner: taken only while the repo is private, a hosted label otherwise. The
/// condition is the private test, or the runner practice's form for a workflow with a `schedule` trigger, which also
/// takes our runner on a scheduled run.
/// Captures that scheduled clause, the source of the runner (twice: it has no back-references) and the fallback label.
const PRIVATE_ONLY: &str = r"^\$\{\{\s*(?:github\.event\.repository\.private|(\(\s*github\.event_name\s*==\s*'schedule'\s*\|\|\s*github\.event\.repository\.private\s*\)))\s*&&\s*(vars\.RUNNER|inputs\.[A-Za-z_][\w-]*)\s*&&\s*fromJSON\(\s*(vars\.RUNNER|inputs\.[A-Za-z_][\w-]*)\s*\)\s*\|\|\s*'([^']*)'\s*\}\}$";

/// What one job's `runs-on` was found to be.
struct Judge<'a> {
    hosted: Regex,
    matrix: Regex,
    private_only: Regex,
    /// The workflow can be called by another one, so its `inputs` come from a caller.
    reusable: bool,
    /// A line passed that keeps scheduled runs on our runner for as long as the variable is set.
    scheduled: bool,
    file: &'a str,
    bad: BTreeSet<String>,
    unsure: BTreeSet<String>,
}

impl Judge<'_> {
    /// A judge with the same rules and nothing found yet, for `file`.
    fn for_file<'b>(&self, file: &'b str, reusable: bool) -> Judge<'b> {
        Judge {
            hosted: self.hosted.clone(),
            matrix: self.matrix.clone(),
            private_only: self.private_only.clone(),
            reusable,
            scheduled: false,
            file,
            bad: BTreeSet::new(),
            unsure: BTreeSet::new(),
        }
    }

    fn bad(&mut self, line: usize, why: &str) {
        self.bad.insert(format!("{}:{line} ({why})", self.file));
    }

    fn unsure(&mut self, line: usize, why: &str) {
        self.unsure.insert(format!("{}:{line} ({why})", self.file));
    }

    fn runs_on(&mut self, node: &Node, job: &Node, from_matrix: bool) {
        match &node.value {
            Value::Scalar(label) => self.label(label, node.line, job, from_matrix),
            Value::Seq(items) => {
                for item in items {
                    self.runs_on(item, job, from_matrix);
                }
            }
            Value::Map(_) => {
                if let Some(labels) = node.get("labels") {
                    self.runs_on(labels, job, from_matrix);
                }
                if node.get("group").is_some() {
                    self.unsure(node.line, "a runner group");
                } else if node.get("labels").is_none() {
                    self.unsure(node.line, "a runs-on that names no label");
                }
            }
        }
    }

    fn label(&mut self, label: &str, line: usize, job: &Node, from_matrix: bool) {
        let label = label.trim();
        let lower = label.to_lowercase();
        if self.runs_ours_only_while_private(label) {
            return;
        }
        if lower.contains("self-hosted") {
            self.bad(line, "self-hosted");
        } else if lower.contains("vars.runner") {
            self.bad(line, "the RUNNER variable");
        } else if self.reusable && lower.contains("inputs.") {
            self.bad(line, "a runner from a caller, without the private test");
        } else if label.contains("${{") {
            let key = self
                .matrix
                .captures(label)
                .and_then(|found| found.get(1))
                .map(|key| key.as_str().to_owned());
            let values = key.map_or_else(Vec::new, |key| matrix_values(job, &key));
            if from_matrix || values.is_empty() {
                self.unsure(line, "an expression whose values are not in the file");
            }
            for value in values {
                self.runs_on(value, job, true);
            }
        } else if !self.hosted.is_match(&lower) {
            self.bad(line, "not a GitHub-hosted label");
        }
    }

    /// The standard line: once the repo is public, only the hosted fallback is left of it (of the scheduled form: for
    /// every event but `schedule`, until the variable is removed).
    fn runs_ours_only_while_private(&mut self, label: &str) -> bool {
        let Some(found) = self.private_only.captures(label) else {
            return false;
        };
        let [clause, tested, read, fallback] =
            [1, 2, 3, 4].map(|group| found.get(group).map(|m| m.as_str()));
        let passes = tested == read
            && fallback.is_some_and(|name| self.hosted.is_match(&name.to_lowercase()));
        self.scheduled |= passes && clause.is_some();
        passes
    }
}

/// Whether `on:` names `event`, as a word, a list item or a key.
fn runs_on_event(root: &Node, event: &str) -> bool {
    let named = |node: &Node| matches!(&node.value, Value::Scalar(name) if name == event);
    root.get("on").is_some_and(|on| match &on.value {
        Value::Scalar(_) => named(on),
        Value::Seq(items) => items.iter().any(named),
        Value::Map(_) => on.get(event).is_some(),
    })
}

/// The check names of every job in a workflow that runs on pull requests: what a ruleset can require. A job that calls
/// another workflow reports other names, so it is left out. A workflow that is not valid YAML is an error.
pub fn pull_request_jobs(repo: &Path) -> io::Result<BTreeSet<String>> {
    let workflow = pattern(r"^\.github/workflows/[^/]*\.ya?ml$")?;
    let (files, _) = tracked_read(repo)?;
    let mut names = BTreeSet::new();
    for file in files.iter().filter(|file| workflow.is_match(&file.name)) {
        let root = parse(&file.text)
            .ok_or_else(|| io::Error::other(format!("{} is not valid YAML", file.name)))?;
        if !runs_on_event(&root, "pull_request") {
            continue;
        }
        if let Some(Value::Map(jobs)) = root.get("jobs").map(|node| &node.value) {
            for (key, job) in jobs.iter().filter(|(_, job)| job.get("uses").is_none()) {
                let title = job.get("name").map(|node| &node.value);
                names.insert(match title {
                    Some(Value::Scalar(name)) => name.clone(),
                    _ => key.clone(),
                });
            }
        }
    }
    Ok(names)
}

/// Every value `matrix.<key>` can take: the list under `key` and the `include` entries.
fn matrix_values<'a>(job: &'a Node, key: &str) -> Vec<&'a Node> {
    let Some(matrix) = job.get("strategy").and_then(|node| node.get("matrix")) else {
        return Vec::new();
    };
    let mut values = Vec::new();
    match matrix.get(key).map(|node| (node, &node.value)) {
        Some((_, Value::Seq(items))) => values.extend(items),
        Some((node, _)) => values.push(node),
        None => {}
    }
    if let Some(Value::Seq(entries)) = matrix.get("include").map(|node| &node.value) {
        values.extend(entries.iter().filter_map(|entry| entry.get(key)));
    }
    values
}

/// No workflow can target a self-hosted runner once the repo is public.
///
/// The `vars.RUNNER` indirection (`runs-on: ${{ vars.RUNNER || 'ubuntu-latest' }}`) fails: an org or repo variable set
/// to a self-hosted label would send a public repo's pull requests to our machine. The standard line
/// `${{ github.event.repository.private && vars.RUNNER && fromJSON(vars.RUNNER) || 'ubuntu-latest' }}` (or the same
/// with an `inputs.<name>` of a reusable workflow) passes: its private test is false in a public repo. The condition may
/// also be `(github.event_name == 'schedule' || github.event.repository.private)`. A pull request never matches its
/// first half, but a scheduled run stays on our runner until the variable is removed, so the `ok` line says that.
///
/// A job that calls a workflow of another repo is `unknown` here, with nothing read from GitHub;
/// [`self_hosted_with`] reads it.
pub fn self_hosted(repo: &Path) -> io::Result<Outcome> {
    self_hosted_with(repo, None)
}

/// [`self_hosted`], reading through `remote` a called workflow of a public repo at the commit that pins it. Its jobs
/// follow the same rules, and `inputs.a || vars.RUNNER || 'label'` is followed with the values the call passes.
pub fn self_hosted_with(repo: &Path, remote: Option<&dyn Remote>) -> io::Result<Outcome> {
    let workflow = pattern(r"^\.github/workflows/.*\.ya?ml$")?;
    let (files, unread) = tracked_read(repo)?;
    let flows: Vec<_> = files
        .into_iter()
        .filter(|file| workflow.is_match(&file.name))
        .collect();
    let hosted = pattern(
        r"^(ubuntu|windows|macos)-(latest|slim|[0-9]{1,4}(\.[0-9]{2})?)(-(arm|arm64|intel|large|xlarge|vs[0-9]{4}))*$",
    )?;
    let matrix = pattern(r"^\$\{\{\s*matrix\.([A-Za-z_][\w-]*)\s*\}\}$")?;
    let private_only = pattern(PRIVATE_ONLY)?;
    // A YAML list item only: a flag such as `--deny-self-hosted-runners` is not a runner.
    let listed = pattern(r#"(?i)^\s*-\s+["']?self-hosted\b"#)?;
    let mut bad: BTreeSet<String> = lines_matching(&flows, &listed)
        .into_iter()
        .map(|hit| format!("{hit} (self-hosted)"))
        .collect();
    let mut unsure: BTreeSet<String> = unread
        .into_iter()
        .filter(|name| workflow.is_match(name))
        .map(|name| format!("{name} (not read)"))
        .collect();
    let mut scheduled = false;
    let calls = called::Calls {
        remote,
        pinned: pattern(called::PINNED)?,
        operand: pattern(called::OPERAND)?,
        listed,
    };
    for file in &flows {
        let Some(root) = parse(&file.text) else {
            unsure.insert(format!("{} (not valid YAML)", file.name));
            continue;
        };
        let mut judge = Judge {
            hosted: hosted.clone(),
            matrix: matrix.clone(),
            private_only: private_only.clone(),
            reusable: runs_on_event(&root, "workflow_call"),
            scheduled: false,
            file: &file.name,
            bad: BTreeSet::new(),
            unsure: BTreeSet::new(),
        };
        if let Some(Value::Map(jobs)) = root.get("jobs").map(|node| &node.value) {
            for (_, job) in jobs {
                if let Some(runs_on) = job.get("runs-on") {
                    judge.runs_on(runs_on, job, false);
                } else if let Some(node) = job.get("uses")
                    && let Value::Scalar(called) = &node.value
                    && !(called.starts_with("./") || called.starts_with("$/"))
                {
                    judge.call(&calls, job, node.line, called);
                }
            }
        }
        scheduled |= judge.scheduled;
        bad.append(&mut judge.bad);
        unsure.append(&mut judge.unsure);
    }
    let bad: Vec<String> = bad.into_iter().collect();
    let unsure: Vec<String> = unsure.into_iter().collect();
    Ok(if !bad.is_empty() {
        Outcome::fail(shown(&bad))
    } else if !unsure.is_empty() {
        Outcome::unknown(format!("cannot tell the runner: {}", shown(&unsure)))
    } else {
        let note = if scheduled {
            "; remove the RUNNER variable when going public, or scheduled runs stay on ours"
        } else {
            ""
        };
        Outcome::ok(format!(
            "{} workflow(s), none self-hosted{note}",
            flows.len()
        ))
    })
}
