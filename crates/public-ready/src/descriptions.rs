//! `public-ready descriptions`: every PUBLIC repo of some GitHub owners, one line per bad description.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::Path;

use crate::checks_remote::{Remote, description_problem, registry_description, registry_entries};

/// The distinct GitHub owners of the shared registry entries, sorted.
pub fn registry_owners(registry: &Path) -> io::Result<Vec<String>> {
    let owners: BTreeSet<String> = registry_entries(&registry.join("shared"))?
        .into_iter()
        .filter_map(|(slug, _)| slug.split('/').next().map(str::to_owned))
        .collect();
    Ok(owners.into_iter().collect())
}

/// One line per bad description among the public repos of `owners` (default: every registry owner), then a
/// summary line. Returns the exit code: 1 when any description is bad, 2 when none is but an owner could not be
/// read or there is no owner, else 0.
pub fn run(
    owners: &[String],
    registry: Option<&Path>,
    remote: &dyn Remote,
    out: &mut dyn Write,
) -> io::Result<u8> {
    let owners = if owners.is_empty() {
        registry.map_or_else(|| Ok(Vec::new()), registry_owners)?
    } else {
        owners.to_vec()
    };
    let mut bad = 0;
    let mut unread = 0;
    let no_owner = owners.is_empty();
    if no_owner {
        writeln!(
            out,
            "unknown descriptions: no owner; name one or give --registry with shared/*.yaml"
        )?;
    }
    for owner in &owners {
        let Some(rows) = remote.public_repos(owner) else {
            writeln!(out, "unknown {owner}: gh repo list failed")?;
            unread += 1;
            continue;
        };
        for (slug, description) in rows {
            let name = slug.rsplit('/').next().unwrap_or_default();
            let wanted = registry_description(registry, &slug)?;
            if let Some(problem) = description_problem(&description, name, &wanted)? {
                bad += 1;
                writeln!(out, "fail    {slug}: {problem}")?;
            }
        }
    }
    let word = if bad > 0 {
        "FAIL"
    } else if unread > 0 || no_owner {
        "UNKNOWN"
    } else {
        "OK"
    };
    writeln!(
        out,
        "{word} descriptions: {bad} bad, {unread} owner(s) unread"
    )?;
    Ok(if bad > 0 {
        1
    } else if unread > 0 || no_owner {
        2
    } else {
        0
    })
}
