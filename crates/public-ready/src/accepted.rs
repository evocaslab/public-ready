//! The `--accepted` file: findings a person has read and accepts, each for one exact object and with a reason.
//!
//! The checked repo has no say in it, so a file inside that repo is refused. An entry names the git object id (a file
//! version, or the commit or tag of a message or name), so a changed file is a new finding.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use toml::Value;

/// The `finding` of a file version whose content was not read (compressed, an LFS pointer, over 10 MB).
pub const NOT_READ: &str = "not-read";

const KEYS: [&str; 3] = ["object", "finding", "reason"];

/// The accepted findings: object id and finding to reason.
#[derive(Clone, Debug, Default)]
pub struct Accepted(BTreeMap<(String, String), String>);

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

    /// The list in `text`: `[[accepted]]` tables with `object`, `finding` and `reason`.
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
                return Err(bad("only object, finding and reason are known keys"));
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
            found.insert(
                (object, text("finding")?.to_owned()),
                text("reason")?.to_owned(),
            );
        }
        Ok(Self(found))
    }

    /// Whether `finding` in exactly this object is accepted.
    #[must_use]
    pub fn holds(&self, object: &str, finding: &str) -> bool {
        self.0
            .contains_key(&(object.to_owned(), finding.to_owned()))
    }
}
