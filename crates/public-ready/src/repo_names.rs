//! A private repo's name in a line of text, as a whole name only.
//!
//! A GitHub owner or repo name is made of ASCII letters, digits, `-`, `_` and `.`, so `owner/widget` is not in
//! `owner/widget-kit`. A real reference must never be missed, so the doubtful cases count: punctuation with no letter or
//! digit behind it (`owner/widget.`, `_owner/widget_`), `..` (a commit range), the suffixes of a repo's own addresses
//! and an escape or percent code right before the name (`\nowner/widget`, `%3Aowner/widget`).

use std::collections::BTreeSet;
use std::io;

use regex::Regex;

use crate::git::pattern;

/// What may follow a repo's name in its own address. GitHub refuses a name that ends in `.git` or `.wiki`; `.atom` is
/// its feed and `.svg` a badge.
const SUFFIXES: [&str; 4] = [".git", ".wiki", ".atom", ".svg"];

/// The compiled names.
pub(crate) struct RepoNames {
    /// Any name anywhere, so a line with none is read once.
    any: Regex,
    /// One per name: in one alternation a name would hide a longer one that starts at the same place.
    each: Vec<Regex>,
}

impl RepoNames {
    /// `None` when `names` holds no name.
    pub(crate) fn new(names: &[String]) -> io::Result<Option<Self>> {
        let names: BTreeSet<String> = names
            .iter()
            .filter(|name| !name.is_empty())
            .map(|name| regex::escape(&name.to_lowercase()))
            .collect();
        if names.is_empty() {
            return Ok(None);
        }
        let each = names
            .iter()
            .map(|name| pattern(&format!("(?i){name}")))
            .collect::<io::Result<Vec<_>>>()?;
        let any: Vec<String> = names.into_iter().collect();
        Ok(Some(Self {
            any: pattern(&format!("(?i){}", any.join("|")))?,
            each,
        }))
    }

    /// Whether `line` holds one of the names as a whole name.
    pub(crate) fn found_in(&self, line: &str) -> bool {
        self.any.is_match(line) && self.each.iter().any(|name| holds(line, name))
    }
}

/// Whether some match of `name` in `line`, overlapping ones too, is a whole name.
fn holds(line: &str, name: &Regex) -> bool {
    let mut at = 0;
    while let Some(found) = name.find_at(line, at) {
        let (Some(before), Some(after)) = (line.get(..found.start()), line.get(found.end()..))
        else {
            return true;
        };
        if starts_name(before) && ends_name(after) {
            return true;
        }
        // Step one character, not past the match: the next one may start inside this one.
        let first = line.get(found.start()..).and_then(|s| s.chars().next());
        at = found.start() + first.map_or(1, char::len_utf8);
        if at > line.len() {
            break;
        }
    }
    false
}

fn is_punctuation(c: char) -> bool {
    matches!(c, '-' | '_' | '.')
}

fn starts_alphanumeric(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// Whether a name may start right after `before`.
fn starts_name(before: &str) -> bool {
    let rest = before.trim_end_matches(is_punctuation);
    let run = before.get(rest.len()..).unwrap_or_default();
    run.contains("..")
        || !rest.ends_with(|c: char| c.is_ascii_alphanumeric())
        || (run.is_empty() && ends_in_code(rest))
}

/// Whether `text` ends in an escape (`\n`, `\t`, `\r`, `\x40`, `\u0040`) or a percent code (`%3A`).
fn ends_in_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    let code = |lead: &[u8], digits: usize| {
        bytes
            .len()
            .checked_sub(lead.len() + digits)
            .and_then(|start| bytes.get(start..))
            .and_then(|tail| tail.split_at_checked(lead.len()))
            .is_some_and(|(head, hex)| head == lead && hex.iter().all(u8::is_ascii_hexdigit))
    };
    ["\\n", "\\t", "\\r"]
        .iter()
        .any(|escape| text.ends_with(escape))
        || code(b"%", 2)
        || code(b"\\x", 2)
        || code(b"\\u", 4)
}

/// Whether a name may end right before `after`.
fn ends_name(after: &str) -> bool {
    let mut rest = after;
    while let Some(tail) = SUFFIXES.iter().find_map(|suffix| {
        let (head, tail) = rest.split_at_checked(suffix.len())?;
        (head.eq_ignore_ascii_case(suffix) && !starts_alphanumeric(tail)).then_some(tail)
    }) {
        rest = tail;
    }
    rest.starts_with("..") || !starts_alphanumeric(rest.trim_start_matches(is_punctuation))
}
