//! The `--accepted` file: findings a person has read and accepts, each for one exact object and with a reason.
//!
//! The checked repo has no say in it, so a file inside that repo is refused. An entry covers one finding: the git object
//! id (a file version, or the commit or tag of a message or name), the place in it, gitleaks' rule and a fingerprint of
//! the value. A changed file, another place or another value is a new finding.

use std::collections::BTreeMap;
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

/// The accepted findings, each with its reason.
#[derive(Clone, Debug, Default)]
pub struct Accepted(BTreeMap<Exact, String>);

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
            found.insert(exact, text("reason")?.to_owned());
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
}
