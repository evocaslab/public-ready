//! What a program reads: the `check --json` report and the `agent-help` text.

use serde_json::{Value, json};

use crate::{Row, verdict};

/// The version of the `check --json` shape; it changes only when a key is removed or changes its meaning.
pub const SCHEMA_VERSION: u32 = 1;

/// The `agent-help` text: commands, report keys and exit codes.
pub const AGENT_HELP: &str = "public-ready: is a repo ready to go public? Read-only, no LLM.

Commands
  public-ready check REPO [--offline] [--quick] [--registry DIR]    one line per check, then the verdict
  public-ready check REPO --accepted FILE                           leave out findings a person accepted
  public-ready check REPO --json                                    the same result as one JSON document
  public-ready check REPO --format ommascore                        one OmmaScore check-result/1 record per check
  public-ready private-names tree REPO --deny-list FILE             listed names in tracked files, as rule#N
  public-ready --help                                               every command and flag

Choose --json or --format, not both: the pair is a usage error (exit 2). The keys below are those of --json.
With --format ommascore the strict@1 verdict goes to stderr and gives the exit code: 0 accept with no unknown,
1 reject, 2 accept with an unknown, or the repo or a names file cannot be read.

check --json keys
  schema_version  1
  tool, version   public-ready and its release
  repo            owner/repo, taken from the folder names
  verdict         ready | fail | unknown
  exit_code       0 | 1 | 2
  results         one object per check: check, status (ok | fail | unknown), detail

Exit codes (lines and --json)
  0  every check passed
  1  a check failed, or an input could not be read
  2  nothing failed, but a check could not run; this is not a pass

Do not make a repo public, change its settings or rewrite its history on the strength of this report.
";

/// The report of one `check` run over `repo` (`owner/repo`).
#[must_use]
pub fn report(repo: &str, rows: &[Row]) -> Value {
    let (word, code) = verdict(rows);
    let results: Vec<Value> = rows
        .iter()
        .map(|row| {
            json!({
                "check": row.id,
                "status": row.outcome.state.to_string(),
                "detail": row.outcome.detail,
            })
        })
        .collect();
    json!({
        "schema_version": SCHEMA_VERSION,
        "tool": "public-ready",
        "version": env!("CARGO_PKG_VERSION"),
        "repo": repo,
        "verdict": word.to_lowercase(),
        "exit_code": code,
        "results": results,
    })
}
