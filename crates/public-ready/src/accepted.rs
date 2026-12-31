//! The `--accepted` file: findings a person has read and accepts, each for one exact object and with a reason.
//!
//! The checked repo has no say in it, so a file inside that repo is refused. An entry covers one finding: the git object
//! id (a file version, or the commit or tag of a message or name), the place in it, gitleaks' rule and a fingerprint of
//! the value. A changed file, another place or another value is a new finding.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use toml::Value;

/// The `finding` of a file version whose content was not read (compressed, an LFS pointer, over 10 MB).
pub const NOT_READ: &str = "not-read";

const KEYS: [&str; 5] = ["object", "place", "finding", "fingerprint", "reason"];

/// What one entry covers. A file version that was not read has no place and no fingerprint: both are empty.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Exact {
    /// The full git object id.
    pub object: String,
    /// gitleaks' rule, or [`NOT_READ`].
    pub finding: String,
    /// Where in the object, as `history-secrets` prints it.
    pub place: String,
    /// The fingerprint of the value.
    pub fingerprint: String,
}

/// The accepted findings, each with the number of its entry in the list, from 1.
#[derive(Clone, Debug, Default)]
pub struct Accepted(BTreeMap<Exact, usize>);

impl Accepted {
    /// Read `path`, the list for a check of `repo`; a list with any bad entry is an error, never half used.
    pub fn read(path: &Path, repo: &Path) -> io::Result<Self> {
        if fs::canonicalize(path)?.starts_with(fs::canonicalize(repo)?) {
            return Err(io::Error::other(
                "the list of accepted findings is inside the checked repo; keep it elsewhere",
            ));
        }
        Self::parse(&fs::read_to_string(path)?)
    }

    /// The list in `text`: `[[accepted]]` tables with `object`, `finding` and `reason`, and `place` and `fingerprint` for a
    /// finding of gitleaks.
    pub fn parse(text: &str) -> io::Result<Self> {
        let table: toml::Table = text
            .parse()
            .map_err(|error: toml::de::Error| io::Error::other(error.message().to_owned()))?;
        if let Some(key) = table.keys().find(|key| *key != "accepted") {
            return Err(io::Error::other(format!("unknown key {key}")));
        }
        let entries = match table.get("accepted") {
            None => &Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(_) => return Err(io::Error::other("`accepted` is not a list of tables")),
        };
        let mut found = BTreeMap::new();
        for (index, entry) in entries.iter().enumerate() {
            let number = index + 1;
            let bad = |why: &str| io::Error::other(format!("entry {number}: {why}"));
            let entry = entry.as_table().ok_or_else(|| bad("not a table"))?;
            if entry.keys().any(|key| !KEYS.contains(&key.as_str())) {
                return Err(bad(
                    "only object, place, finding, fingerprint and reason are known keys",
                ));
            }
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| bad(&format!("no {key}")))
            };
            let object = text("object")?.to_ascii_lowercase();
            if !matches!(object.len(), 40 | 64) || !object.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(bad("object is not a full git object id"));
            }
            let finding = text("finding")?;
            let (place, fingerprint) = if finding != NOT_READ {
                (text("place")?, text("fingerprint")?)
            } else if entry.contains_key("place") || entry.contains_key("fingerprint") {
                return Err(bad(
                    "not-read covers the whole file: no place, no fingerprint",
                ));
            } else {
                ("", "")
            };
            let exact = Exact {
                object,
                finding: finding.to_owned(),
                place: place.to_owned(),
                fingerprint: fingerprint.to_owned(),
            };
            text("reason")?;
            found.insert(exact, number);
        }
        Ok(Self(found))
    }

    /// Whether exactly this finding is accepted.
    #[must_use]
    pub fn holds(&self, finding: &Exact) -> bool {
        self.0.contains_key(finding)
    }

    /// Whether a person accepts that this file version was not read in full.
    #[must_use]
    pub fn is_read(&self, object: &str) -> bool {
        self.holds(&Exact {
            object: object.to_owned(),
            finding: NOT_READ.to_owned(),
            place: String::new(),
            fingerprint: String::new(),
        })
    }

    /// The numbers of the entries that match nothing, in list order.
    ///
    /// `matched` are all the findings of a history read to its end, `unread` the ids of the file versions not read in
    /// full. A finding entry for such an object is never called unused: what it names may be in the part not read.
    pub(crate) fn unused(
        &self,
        matched: &BTreeSet<Exact>,
        unread: &BTreeSet<&String>,
    ) -> Vec<usize> {
        let mut numbers: Vec<usize> = self
            .0
            .iter()
            .filter(|(entry, _)| !unread.contains(&entry.object) && !matched.contains(entry))
            .map(|(_, number)| *number)
            .collect();
        numbers.sort_unstable();
        numbers
    }
}

#[cfg(test)]
mod tests {
    use super::{Accepted, BTreeSet, Exact};

    #[test]
    fn only_an_entry_without_a_match_in_a_read_object_is_unused() {
        let id = |c: &str| c.repeat(40);
        let finding = |object: &str| {
            format!(
                "[[accepted]]\nobject = \"{object}\"\nplace = \"line 1\"\nfinding = \"rule\"\n\
                 fingerprint = \"0123\"\nreason = \"r\"\n"
            )
        };
        let not_read = |object: &str| {
            format!("[[accepted]]\nobject = \"{object}\"\nfinding = \"not-read\"\nreason = \"r\"\n")
        };
        let text = [
            finding(&id("d")),
            finding(&id("a")),
            finding(&id("b")),
            not_read(&id("b")),
            not_read(&id("c")),
        ]
        .concat();
        let accepted = Accepted::parse(&text).expect("list");
        let matched = BTreeSet::from([Exact {
            object: id("a"),
            finding: "rule".to_owned(),
            place: "line 1".to_owned(),
            fingerprint: "0123".to_owned(),
        }]);
        let unread = id("b");
        assert_eq!(
            accepted.unused(&matched, &BTreeSet::from([&unread])),
            [1, 5]
        );
    }
}
