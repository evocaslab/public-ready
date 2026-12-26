//! What a repo would publish: the tracked files, every commit, tag, ref name and file version of the history, and
//! the same on every ref of a mirror clone of `origin`.
//!
//! What cannot be read is a gap, never silently skipped: a check with a gap and no finding is `unknown`. The history
//! is read blob by blob (`git cat-file --batch`), not as patches, so removed files, merge results and UTF-16 text are
//! seen. Refs of other remotes and the stash are left out: they never reach the public repo.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::accepted::{Accepted, NOT_READ};
use crate::checks::shown;
use crate::checks_remote::{LiveRemote, Remote};
use crate::git::{TrackedFile, git, whole_history};
use crate::{Options, Outcome};

/// File versions not read in full: blob id to its first place and why.
pub type Opaque = BTreeMap<String, (String, &'static str)>;

/// Largest file or file version read, in bytes; a larger one is a gap.
pub const MAX_BLOB: u64 = 10_000_000;

/// The shortest run of printable characters read from a binary file.
const MIN_RUN: usize = 6;

/// Where a line of the history stands.
#[derive(Clone, Copy, Debug)]
pub enum Spot<'a> {
    /// A commit message.
    Message,
    /// An author, committer or tagger, as `name <address>`.
    Identity,
    /// The message of an annotated tag.
    TagMessage,
    /// The name of a branch, tag or other ref.
    RefName,
    /// A file's path.
    FileName,
    /// A line of the file at this path.
    Content(&'a str),
}

/// What a line holds: the rule names of the findings; empty when it is clean.
pub type Classify<'a> = dyn Fn(Spot<'_>, &str) -> Vec<&'static str> + 'a;

/// What the history scan found and what it could not read.
#[derive(Debug, Default)]
pub struct Published {
    /// One finding per commit (or tag), place and rule; never the matched value.
    pub hits: BTreeSet<String>,
    /// Findings only on `origin`'s refs (a pull request ref, say).
    pub origin_only: BTreeSet<String>,
    /// What was not read, in words.
    pub gaps: Vec<String>,
    /// File versions whose content was not read, accepted ones left out by [`judged`].
    pub opaque: Opaque,
}

/// A mirror clone of `origin`, made once per run.
pub enum Mirrored {
    /// The clone has no `origin`.
    NoOrigin,
    /// `--offline`.
    Offline,
    /// `origin` could not be cloned.
    Failed,
    /// Where the mirror is; removed when the run ends.
    At(tempfile::TempDir),
}

impl fmt::Debug for Mirrored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoOrigin => "NoOrigin",
            Self::Offline => "Offline",
            Self::Failed => "Failed",
            Self::At(_) => "At",
        })
    }
}

/// `git` in `repo` without the hook variables, replace refs or lazy fetching, any of which would change what is read.
fn command(repo: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.args(args).current_dir(repo);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    whole_history(&mut command);
    command.env("GIT_NO_LAZY_FETCH", "1");
    command
}

/// The error names the subcommand only: git's own message could repeat a private name.
fn failed(args: &[&str]) -> io::Error {
    let sub = args.first().copied().unwrap_or_default();
    io::Error::other(format!("git {sub} failed; run it by hand to see why"))
}

/// A temporary file holding `text`, ready to be a child's stdin.
pub(crate) fn as_stdin(text: &str) -> io::Result<Stdio> {
    let mut file = tempfile::tempfile()?;
    file.write_all(text.as_bytes())?;
    file.rewind()?;
    Ok(Stdio::from(file))
}

/// The standard output of a `git` call that must succeed.
pub(crate) fn read_git(repo: &Path, args: &[&str], input: Option<&str>) -> io::Result<String> {
    let mut command = command(repo, args);
    if let Some(input) = input {
        command.stdin(as_stdin(input)?);
    }
    let output = command.output()?;
    if !output.status.success() {
        return Err(failed(args));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether the clone lacks a part of its history.
pub fn is_shallow(repo: &Path) -> io::Result<bool> {
    Ok(read_git(repo, &["rev-parse", "--is-shallow-repository"], None)?.trim() == "true")
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().copied().map(unit);
    char::decode_utf16(units)
        .map(|found| found.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The text of a file: UTF-8, UTF-16 or UTF-32 as text, anything else with NUL bytes as its printable runs.
#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let zeros = |skip: usize, step: usize| {
        bytes
            .iter()
            .skip(skip)
            .step_by(step)
            .filter(|byte| **byte == 0)
            .count()
    };
    let all = zeros(0, 1);
    if all.saturating_mul(10) > bytes.len().saturating_mul(6) {
        // UTF-32: two zeros of every four bytes at one end, hardly any in the low byte at the other.
        let unit = bytes.len() / 4;
        let full = |skip: usize| zeros(skip, 4).saturating_mul(10) >= unit.saturating_mul(9);
        let low = |skip: usize| zeros(skip, 4).saturating_mul(2) < unit;
        let wide = (full(2) && full(3) && low(0)) || (full(0) && full(1) && low(3));
        // Elsewhere NULs part one field from the next.
        let kept: Vec<u8> = if wide {
            bytes.iter().copied().filter(|byte| *byte != 0).collect()
        } else {
            bytes
                .iter()
                .map(|byte| if *byte == 0 { b'\n' } else { *byte })
                .collect()
        };
        return String::from_utf8_lossy(&kept).into_owned();
    }
    match bytes {
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, u16::from_be_bytes),
        _ if all == 0 => return String::from_utf8_lossy(bytes).into_owned(),
        _ => {}
    }
    let half = bytes.len() / 2;
    let (even, odd) = (zeros(0, 2), zeros(1, 2));
    let mostly = |count: usize| count.saturating_mul(10) > half.saturating_mul(3);
    let hardly = |count: usize| count.saturating_mul(10) < half;
    if mostly(odd) && hardly(even) {
        return utf16(bytes, u16::from_le_bytes);
    }
    if mostly(even) && hardly(odd) {
        return utf16(bytes, u16::from_be_bytes);
    }
    let runs: Vec<String> = bytes
        .split(|byte| !(byte.is_ascii_graphic() || *byte == b' ' || *byte == b'\t'))
        .filter(|run| run.len() >= MIN_RUN)
        .map(|run| String::from_utf8_lossy(run).into_owned())
        .collect();
    runs.join("\n")
}

/// Every tracked file decoded, and the paths that could not be read (too large, missing or unreadable).
///
/// A symlink's text is its target; a submodule is another repo and is left out.
pub fn tracked_read(repo: &Path) -> io::Result<(Vec<TrackedFile>, Vec<String>)> {
    let listing = read_git(repo, &["ls-files", "-z"], None)?;
    let (mut files, mut unread) = (Vec::new(), Vec::new());
    for name in listing.split('\0').filter(|name| !name.is_empty()) {
        let path = repo.join(name);
        let read = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => continue,
            Ok(meta) if meta.is_symlink() => {
                fs::read_link(&path).map(|target| (target.to_string_lossy().into_owned(), None))
            }
            Ok(meta) if meta.len() <= MAX_BLOB => {
                fs::read(&path).map(|bytes| (decode(&bytes), opaque(name, &bytes)))
            }
            Ok(_) | Err(_) => {
                unread.push(name.to_owned());
                continue;
            }
        };
        match read {
            Ok((text, opaque)) => files.push(TrackedFile {
                name: name.to_owned(),
                text,
                opaque,
            }),
            Err(_) => unread.push(name.to_owned()),
        }
    }
    Ok((files, unread))
}

/// How the files start that hold their text compressed.
const PACKED: [&[u8]; 18] = [
    b"PK\x03\x04",
    b"PK\x05\x06",
    b"PK\x07\x08",
    b"\x1f\x8b",
    b"\x1f\x9d",
    b"BZh",
    b"\xfd7zXZ\0",
    b"\x28\xb5\x2f\xfd",
    b"\x04\x22\x4d\x18",
    b"7z\xbc\xaf\x27\x1c",
    b"Rar!",
    b"LZIP",
    b"MSCF",
    b"xar!",
    b"!<arch>\n",
    b"%PDF-",
    b"PACK\0\0\0",
    b"# v2 git bundle",
];

/// Why the bytes at this path do not show all they hold: a compressed file by its start or its name, or a Git LFS
/// pointer, whose file is stored elsewhere and goes public too.
fn opaque(path: &str, bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"version https://git-lfs.github.com/spec/") {
        Some("LFS pointer")
    } else if is_packed(path) || PACKED.iter().any(|start| bytes.starts_with(start)) {
        Some("compressed")
    } else {
        None
    }
}

/// Whether the file at this path holds its text compressed, by its name.
fn is_packed(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "zip"
                    | "gz"
                    | "tgz"
                    | "bz2"
                    | "xz"
                    | "zst"
                    | "7z"
                    | "rar"
                    | "jar"
                    | "whl"
                    | "crate"
                    | "pdf"
                    | "docx"
                    | "xlsx"
                    | "pptx"
                    | "odt"
                    | "ods"
            )
        })
}

/// The files of `files` that were not read in full, by the blob id the index has for them.
pub(crate) fn opaque_of(repo: &Path, files: &[TrackedFile]) -> io::Result<Opaque> {
    let wanted: BTreeMap<&str, &'static str> = files
        .iter()
        .filter_map(|file| Some((file.name.as_str(), file.opaque?)))
        .collect();
    if wanted.is_empty() {
        return Ok(Opaque::new());
    }
    Ok(git(repo, &["ls-files", "-s", "-z"])?
        .split('\0')
        .filter_map(|entry| entry.split_once('\t'))
        .filter_map(|(meta, name)| {
            let id = meta.split_whitespace().nth(1)?;
            Some((id.to_owned(), (name.to_owned(), *wanted.get(name)?)))
        })
        .collect())
}

/// The findings of one scan, built line by line.
struct Scan<'a> {
    classify: &'a Classify<'a>,
    hits: BTreeSet<String>,
    opaque: Opaque,
    /// Everything but file contents, kept for a reader that takes text.
    lines: Option<Vec<MetaLine>>,
    /// Gets every file version's text.
    sink: Option<&'a mut BlobSink<'a>>,
}

/// A line that is not in a file: a message, an identity or a name.
pub(crate) struct MetaLine {
    /// The short id of the commit or tag it belongs to.
    pub at: String,
    /// What it is, in words.
    pub what: &'static str,
    /// The line.
    pub text: String,
}

/// Takes a blob id, its places (path to commit) and its text.
pub(crate) type BlobSink<'a> =
    dyn FnMut(&str, &BTreeMap<String, String>, &str) -> io::Result<()> + 'a;

impl Scan<'_> {
    /// A path that itself holds a finding is never repeated.
    fn shown_path<'p>(&self, path: &'p str) -> &'p str {
        if (self.classify)(Spot::FileName, path).is_empty() {
            path
        } else {
            "a file"
        }
    }

    fn line(&mut self, at: &str, spot: Spot<'_>, line: &str) {
        let what = match spot {
            Spot::Message => "commit message",
            Spot::Identity => "author, committer or tagger",
            Spot::TagMessage => "tag message",
            Spot::RefName => "ref name",
            Spot::FileName => "file name",
            Spot::Content(_) => "",
        };
        if let Some(lines) = &mut self.lines
            && !what.is_empty()
        {
            lines.push(MetaLine {
                at: at.to_owned(),
                what,
                text: line.to_owned(),
            });
        }
        for what in (self.classify)(spot, line) {
            let place = match spot {
                Spot::Message => format!("{at} message"),
                Spot::Identity => format!("{at} author, committer or tagger"),
                Spot::TagMessage => format!("tag at {at}"),
                Spot::RefName => format!("ref name at {at}"),
                Spot::FileName => format!("{at} file name"),
                Spot::Content(path) => format!("{at} {}", self.shown_path(path)),
            };
            self.hits.insert(format!("{place} ({what})"));
        }
    }
}

/// What the refs lead to.
#[derive(Default)]
struct Tips {
    /// Commit ids, the input of `git log --stdin`.
    commits: BTreeSet<String>,
    /// Blob ids a ref or tag points to directly, with the short id that names them.
    blobs: Vec<(String, String)>,
}

impl Tips {
    fn add(&mut self, repo: &Path, kind: &str, id: &str, short: &str) -> io::Result<()> {
        match kind {
            "commit" => {
                self.commits.insert(id.to_owned());
            }
            "blob" => self.blobs.push((id.to_owned(), short.to_owned())),
            "tree" => {
                let listing = read_git(repo, &["ls-tree", "-r", "-z", id], None)?;
                for entry in listing.split('\0') {
                    let mut words = entry.split_whitespace();
                    if words.nth(1) == Some("blob")
                        && let Some(blob) = words.next()
                    {
                        self.blobs.push((blob.to_owned(), short.to_owned()));
                    }
                }
            }
            _ => return Err(io::Error::other("a ref points to an unknown object type")),
        }
        Ok(())
    }
}

/// An annotated tag's tagger and message, then what it points to.
fn read_tag(
    repo: &Path,
    id: &str,
    short: &str,
    scan: &mut Scan<'_>,
    tips: &mut Tips,
) -> io::Result<()> {
    let text = read_git(repo, &["cat-file", "tag", id], None)?;
    let (head, message) = text.split_once("\n\n").unwrap_or((text.as_str(), ""));
    let header = |key: &str| head.lines().find_map(|line| line.strip_prefix(key));
    if let Some(tagger) = header("tagger ") {
        // The trailing time stamp is not part of the identity.
        let who = tagger.rsplit_once('>').map_or(tagger, |(who, _)| who);
        scan.line(short, Spot::Identity, &format!("{who}>"));
    }
    for line in message.lines() {
        scan.line(short, Spot::TagMessage, line);
    }
    match (header("object "), header("type ")) {
        (Some(object), Some("tag")) => read_tag(repo, object, short, scan, tips),
        (Some(object), Some(kind)) => tips.add(repo, kind, object, short),
        _ => Err(io::Error::other("an annotated tag names no object")),
    }
}

/// The names of the refs that go public, and what they lead to.
fn read_refs(repo: &Path, scan: &mut Scan<'_>) -> io::Result<Tips> {
    let listing = read_git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)%00%(objecttype)%00%(objectname)%00%(objectname:short)",
        ],
        None,
    )?;
    let mut tips = Tips::default();
    for record in listing.lines() {
        let mut fields = record.split('\0');
        let (Some(name), Some(kind), Some(id), Some(short)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(io::Error::other("git for-each-ref gave a short record"));
        };
        let other_remote =
            name.starts_with("refs/remotes/") && !name.starts_with("refs/remotes/origin/");
        if other_remote || name == "refs/stash" {
            continue;
        }
        scan.line(short, Spot::RefName, name);
        if kind == "tag" {
            read_tag(repo, id, short, scan, &mut tips)?;
        } else {
            tips.add(repo, kind, id, short)?;
        }
    }
    // A detached HEAD; absent in an empty repo.
    let head = command(repo, &["rev-parse", "-q", "--verify", "HEAD"]).output()?;
    if head.status.success() {
        let id = String::from_utf8_lossy(&head.stdout).trim().to_owned();
        tips.commits.insert(id);
    }
    Ok(tips)
}

/// Every file version: blob id to path to the first commit that had it there.
type Blobs = BTreeMap<String, BTreeMap<String, String>>;

/// Commit messages and identities of everything `input` reaches.
fn read_commits(repo: &Path, input: &str, scan: &mut Scan<'_>) -> io::Result<()> {
    let log = read_git(
        repo,
        &[
            "log",
            "--stdin",
            "-z",
            "--no-show-signature",
            "--format=%h%x00%an <%ae>%x00%cn <%ce>%x00%B",
        ],
        Some(input),
    )?;
    let fields: Vec<&str> = log.split('\0').collect();
    for [sha, author, committer, message] in fields.as_chunks::<4>().0 {
        scan.line(sha, Spot::Identity, author);
        scan.line(sha, Spot::Identity, committer);
        for line in message.lines() {
            scan.line(sha, Spot::Message, line);
        }
    }
    Ok(())
}

/// Every file name of everything `input` reaches, and the blobs to read.
fn read_paths(repo: &Path, input: &str, scan: &mut Scan<'_>) -> io::Result<Blobs> {
    let raw = read_git(
        repo,
        &[
            "log",
            "--stdin",
            "--topo-order",
            "--reverse",
            "--no-show-signature",
            "--raw",
            "-z",
            "--no-abbrev",
            "--root",
            "--no-renames",
            "--diff-merges=first-parent",
            "--format=%x01%h",
        ],
        Some(input),
    )?;
    let mut blobs = Blobs::new();
    let mut names: BTreeSet<&str> = BTreeSet::new();
    let mut sha = "";
    let mut tokens = raw.split('\0');
    while let Some(token) = tokens.next() {
        let token = token.trim_start_matches('\n');
        if let Some(found) = token.strip_prefix('\u{1}') {
            sha = found.trim_end();
            continue;
        }
        if !token.starts_with(':') {
            continue;
        }
        let Some(path) = tokens.next() else {
            return Err(io::Error::other("git log --raw ends without a path"));
        };
        if names.insert(path) {
            scan.line(sha, Spot::FileName, path);
        }
        let mut meta = token.split_whitespace();
        let mode = meta.nth(1).unwrap_or_default();
        let blob = meta.nth(1).unwrap_or_default();
        // A deletion has no new blob; mode 160000 is a submodule commit.
        if mode != "160000" && blob.chars().any(|c| c != '0') {
            blobs
                .entry(blob.to_owned())
                .or_default()
                .entry(path.to_owned())
                .or_insert_with(|| sha.to_owned());
        }
    }
    Ok(blobs)
}

/// Read every blob once and give its lines to each path it had.
fn read_blobs(repo: &Path, blobs: &Blobs, scan: &mut Scan<'_>) -> io::Result<()> {
    if blobs.is_empty() {
        return Ok(());
    }
    let ids: String = blobs.keys().flat_map(|id| [id.as_str(), "\n"]).collect();
    let args = ["cat-file", "--batch"];
    let mut child = command(repo, &args)
        .stdin(as_stdin(&ids)?)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut out = BufReader::new(child.stdout.take().ok_or_else(|| failed(&args))?);
    for (id, places) in blobs {
        let mut header = String::new();
        if out.read_line(&mut header)? == 0 {
            return Err(failed(&args));
        }
        let gap = |scan: &mut Scan<'_>, why: &'static str| {
            if let Some((path, sha)) = places.iter().next() {
                let place = format!("{sha} {}", scan.shown_path(path));
                scan.opaque.insert(id.clone(), (place, why));
            }
        };
        // `<id> <type> <size>`, or `<id> missing`.
        let Some(size) = header
            .split_whitespace()
            .nth(2)
            .and_then(|size| size.parse::<u64>().ok())
        else {
            gap(scan, "missing");
            continue;
        };
        let mut content = out.by_ref().take(size);
        if size > MAX_BLOB {
            io::copy(&mut content, &mut io::sink())?;
            gap(scan, "over 10 MB");
        } else {
            let mut bytes = Vec::new();
            content.read_to_end(&mut bytes)?;
            if let Some(why) = places.keys().find_map(|path| opaque(path, &bytes)) {
                gap(scan, why);
            }
            let text = decode(&bytes);
            if let Some(sink) = &mut scan.sink {
                sink(id, places, &text)?;
            }
            for (path, sha) in places {
                for line in text.lines() {
                    scan.line(sha, Spot::Content(path), line);
                }
            }
        }
        let mut newline = [0_u8];
        out.read_exact(&mut newline)?;
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(failed(&args))
    }
}

/// Findings in the history of one clone, the file versions that could not be read and the compressed files.
fn scan_repo<'a>(repo: &Path, classify: &'a Classify<'a>) -> io::Result<Scan<'a>> {
    let mut scan = Scan {
        classify,
        hits: BTreeSet::new(),
        opaque: Opaque::new(),
        lines: None,
        sink: None,
    };
    walk(repo, &mut scan)?;
    Ok(scan)
}

/// Every line outside the files, and the file versions not read in full; `sink` gets the text of the others.
pub(crate) fn texts<'a>(
    repo: &Path,
    sink: &'a mut BlobSink<'a>,
) -> io::Result<(Vec<MetaLine>, Opaque)> {
    let mut scan = Scan {
        classify: &|_, _| Vec::new(),
        hits: BTreeSet::new(),
        opaque: Opaque::new(),
        lines: Some(Vec::new()),
        sink: Some(sink),
    };
    walk(repo, &mut scan)?;
    Ok((scan.lines.unwrap_or_default(), scan.opaque))
}

/// Read every ref, commit, tag, name and file version of `repo` into `scan`.
fn walk(repo: &Path, scan: &mut Scan<'_>) -> io::Result<()> {
    let tips = read_refs(repo, scan)?;
    let mut blobs = if tips.commits.is_empty() {
        Blobs::new()
    } else {
        let input: String = tips
            .commits
            .iter()
            .flat_map(|id| [id.as_str(), "\n"])
            .collect();
        read_commits(repo, &input, scan)?;
        read_paths(repo, &input, scan)?
    };
    for (blob, short) in tips.blobs {
        blobs
            .entry(blob)
            .or_default()
            .entry("a tagged object".to_owned())
            .or_insert(short);
    }
    read_blobs(repo, &blobs, scan)
}

/// The mirror of `origin` this run already made, else a new one.
pub fn mirror_of(repo: &Path, options: &Options) -> io::Result<Arc<Mirrored>> {
    if let Some(mirrored) = &options.mirrored {
        return Ok(Arc::clone(mirrored));
    }
    let output = command(repo, &["remote", "get-url", "origin"]).output()?;
    let url = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || url.is_empty() {
        return Ok(Arc::new(Mirrored::NoOrigin));
    }
    if options.offline {
        return Ok(Arc::new(Mirrored::Offline));
    }
    let live = LiveRemote;
    let remote: &dyn Remote = options.remote.as_deref().unwrap_or(&live);
    let folder = tempfile::tempdir()?;
    Ok(Arc::new(
        if remote.mirror(&url, &folder.path().join("mirror.git")) {
            Mirrored::At(folder)
        } else {
            Mirrored::Failed
        },
    ))
}

/// Scan the history of `repo` and, with `origin`, of every ref of its mirror.
pub fn published(
    repo: &Path,
    options: &Options,
    origin: bool,
    classify: &Classify<'_>,
) -> io::Result<Published> {
    let Scan {
        hits, mut opaque, ..
    } = scan_repo(repo, classify)?;
    let mut gaps = Vec::new();
    if is_shallow(repo)? {
        gaps.push("shallow clone: the older history is not here".to_owned());
    }
    let mut origin_only = BTreeSet::new();
    if origin {
        match &*mirror_of(repo, options)? {
            Mirrored::NoOrigin => {}
            Mirrored::Offline => gaps.push("origin's other refs not read (--offline)".to_owned()),
            Mirrored::Failed => gaps.push("origin could not be mirrored".to_owned()),
            Mirrored::At(folder) => {
                let mirror = scan_repo(&folder.path().join("mirror.git"), classify)?;
                origin_only = mirror.hits.difference(&hits).cloned().collect();
                opaque.extend(mirror.opaque);
            }
        }
    }
    Ok(Published {
        hits,
        origin_only,
        gaps,
        opaque,
    })
}

/// The gap of the file versions not read in full, without the accepted ones.
pub(crate) fn opaque_gap(opaque: &Opaque, accepted: &Accepted) -> Option<String> {
    let left: Vec<String> = opaque
        .iter()
        .filter(|(id, _)| !accepted.holds(id, NOT_READ))
        .map(|(id, (place, why))| format!("{place} ({why}, object {id})"))
        .collect();
    (!left.is_empty()).then(|| {
        format!(
            "{} file version(s) not read or not unpacked: {}",
            left.len(),
            shown(&left)
        )
    })
}

/// `fail` with every finding, else `unknown` with every gap, else `ok`.
///
/// `tree` are findings in the tracked files, `history` is `None` when the history is not read (`--quick`).
pub(crate) fn judged(
    tree: &[String],
    history: Option<Published>,
    mut gaps: Vec<String>,
    mut opaque: Opaque,
    accepted: &Accepted,
    ok: impl FnOnce() -> String,
) -> Outcome {
    let mut found = Vec::new();
    if !tree.is_empty() {
        found.push(shown(tree));
    }
    if let Some(history) = history {
        let listed: Vec<String> = history.hits.into_iter().collect();
        if !listed.is_empty() {
            found.push(format!("history: {}", shown(&listed)));
        }
        let remote: Vec<String> = history.origin_only.into_iter().collect();
        if !remote.is_empty() {
            found.push(format!("on origin only (a pull ref?): {}", shown(&remote)));
        }
        gaps.extend(history.gaps);
        opaque.extend(history.opaque);
    }
    gaps.extend(opaque_gap(&opaque, accepted));
    if !found.is_empty() {
        Outcome::fail(found.join("; "))
    } else if !gaps.is_empty() {
        Outcome::unknown(format!("nothing found, but {}", gaps.join("; ")))
    } else {
        Outcome::ok(ok())
    }
}
