//! `--format ommascore`: the rows as `OmmaScore` `check-result/1` records, judged by the `strict@1` policy.
//!
//! The record type and the verdict are `ommascore-core`'s. `unknown` stays `unknown`: it counts in no health value and
//! lowers coverage. `strict@1` accepts from 80 % coverage, so it can accept a set that has a few unknown records;
//! [`exit_code`] still gives 2 for such a set, because unknown is never a pass.

use std::io;

use ommascore_core::{CheckResult, Outcome as Recorded, Policy, Verdict, verdict};

use crate::{Row, State};

/// The policy that gives the exit code, by name and version so a new library default does not change it.
const POLICY: &str = "strict@1";

/// Every check weighs the same, and enough that one fail rejects (`strict@1` rejects a fail of weight 40 or more).
const WEIGHT: u8 = 50;

/// The checks are deterministic rules, not guesses.
const CONFIDENCE: u8 = 100;

/// The tool and build in each record, the same text as `--version`.
const CHECKER: &str = concat!(
    "public-ready ",
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("PUBLIC_READY_BUILD"),
    ")"
);

/// One record per row, in row order; `subject` is the repo (`owner/name`).
#[must_use]
pub fn records(subject: &str, rows: &[Row]) -> Vec<CheckResult> {
    rows.iter()
        .map(|row| CheckResult {
            subject: subject.to_owned(),
            check: row.id.to_owned(),
            checker: Some(CHECKER.to_owned()),
            outcome: match row.outcome.state {
                State::Ok => Recorded::Pass,
                State::Fail => Recorded::Fail,
                State::Unknown => Recorded::Unknown,
            },
            weight: WEIGHT,
            confidence: CONFIDENCE,
            evidence: Some(row.outcome.detail.clone()).filter(|detail| !detail.is_empty()),
            part: None,
            suppression: None,
            // `check-result/2` only: the records stay version 1, which an older reader accepts.
            schema: None,
            finding: None,
            location: None,
            fix: None,
            url: None,
        })
        .collect()
}

/// The `strict@1` verdict on records of one subject.
///
/// The verdict reads its date only for suppressions. These records carry none, so it gets an empty one, with which no
/// suppression would hold (fail closed).
pub fn judge(records: &[CheckResult]) -> io::Result<Verdict> {
    let policy = Policy::builtin(POLICY).map_err(io::Error::other)?;
    verdict(records, &policy, "").map_err(io::Error::other)
}

/// The exit code for `records` and their [`judge`] verdict: 1 on a reject, 2 on an accept with any `unknown` record,
/// 0 on an accept with none.
#[must_use]
pub fn exit_code(records: &[CheckResult], verdict: &Verdict) -> u8 {
    if !verdict.accept {
        1
    } else if records
        .iter()
        .any(|record| record.outcome == Recorded::Unknown)
    {
        2
    } else {
        0
    }
}
