//! GitHub through the `gh` program, and the waiting while GitHub has a repo locked.

use std::cell::RefCell;
use std::fmt;
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::Value;

/// What GitHub answers for a short time after a visibility change.
const LOCKED: &str = "Repository has been locked";

/// Seconds between the tries while the repo is locked, 300 in all.
const PAUSES: [u64; 7] = [5, 10, 20, 40, 75, 75, 75];

/// The outside: `gh` and the clock. Injected, so the tests never reach GitHub.
pub trait World: fmt::Debug {
    /// Run `gh` with `args`; the output, or what it said when it failed.
    fn gh(&self, args: &[&str], stdin: Option<&str>) -> Result<String, String>;
    /// Wait.
    fn pause(&self, seconds: u64);
}

/// The real `gh` and the real clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live;

impl World for Live {
    fn gh(&self, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        let failed = |why: io::Error| format!("gh: {why}");
        let mut child = Command::new("gh")
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        if let Some(text) = stdin
            && let Some(mut pipe) = child.stdin.take()
        {
            pipe.write_all(text.as_bytes()).map_err(failed)?;
        }
        let output = child.wait_with_output().map_err(failed)?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
        if output.status.success() {
            Ok(text(&output.stdout))
        } else {
            Err(one_line(&text(&output.stderr)))
        }
    }

    fn pause(&self, seconds: u64) {
        // on stderr, so the result lines stay clean; a closed stderr is no reason to stop
        drop(writeln!(io::stderr(), "waiting {seconds} s for GitHub"));
        thread::sleep(Duration::from_secs(seconds));
    }
}

/// `text` on one line.
#[must_use]
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// GitHub calls about one repo; they share the pauses of its lock.
#[derive(Debug)]
pub struct Repo<'a> {
    /// `owner/repo`.
    pub slug: &'a str,
    /// The outside.
    pub world: &'a dyn World,
    pauses: RefCell<Vec<u64>>,
}

impl<'a> Repo<'a> {
    /// The calls about `slug`.
    #[must_use]
    pub fn new(slug: &'a str, world: &'a dyn World) -> Self {
        let mut pauses = PAUSES.to_vec();
        pauses.reverse();
        Self {
            slug,
            world,
            pauses: RefCell::new(pauses),
        }
    }

    /// `gh api` of `repos/<slug><path>`; waits while the repo is locked, and only then.
    pub fn api(&self, path: &str, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        let url = format!("repos/{}{path}", self.slug);
        let mut words = vec!["api"];
        words.extend(args);
        words.push(&url);
        loop {
            let why = match self.world.gh(&words, stdin) {
                Ok(text) => return Ok(text),
                Err(why) => why,
            };
            if !why.contains(LOCKED) {
                return Err(why);
            }
            let Some(seconds) = self.pauses.borrow_mut().pop() else {
                return Err(why);
            };
            self.world.pause(seconds);
        }
    }

    /// GET `path` as JSON.
    pub fn read(&self, path: &str) -> Result<Value, String> {
        json(&self.api(path, &[], None)?)
    }

    /// Send `body` to `path`.
    pub fn send(&self, method: &str, path: &str, body: &Value) -> Result<(), String> {
        self.api(
            path,
            &["-X", method, "--input", "-"],
            Some(&body.to_string()),
        )
        .map(drop)
    }

    /// Call `path` with `method` and no body.
    pub fn call(&self, method: &str, path: &str) -> Result<(), String> {
        self.api(path, &["-X", method], None).map(drop)
    }
}

/// Parse an answer.
pub fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|why| format!("GitHub's answer is not JSON ({why})"))
}
