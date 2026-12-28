//! What the bytes of a file say, and whether that is all they say.
//!
//! A file counts as read in full only when it is text in a Unicode encoding from its first byte to its last, or a
//! picture whose every part is known and holds nothing hidden. Anything else is read as far as it goes and is a gap.

use std::ffi::OsStr;
use std::path::Path;

/// The shortest run of printable characters read from a binary file.
const MIN_RUN: usize = 6;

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

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// PNG chunks that describe the pixels, with no room for a text.
const PLAIN_CHUNKS: [&[u8; 4]; 14] = [
    b"IHDR", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"sBIT", b"bKGD", b"hIST", b"pHYs", b"tIME",
    b"cICP", b"mDCV", b"cLLI", b"acTL",
];

/// The largest of [`PLAIN_CHUNKS`] (a `hIST` or `tRNS` for 256 colours).
const MAX_PLAIN: usize = 512;

/// The text in the bytes of the file with these paths, and why it is not all they hold: compressed content, a Git LFS pointer (its
/// file is stored elsewhere and goes public too) or a binary file.
pub(crate) fn read<'a>(
    mut paths: impl Iterator<Item = &'a str>,
    bytes: &[u8],
) -> (String, Option<&'static str>) {
    if let Some(text) = icon(bytes).or_else(|| png(bytes)) {
        return (text, None);
    }
    let (text, whole) = decoded(bytes);
    let gap = if bytes.starts_with(b"version https://git-lfs.github.com/spec/") {
        Some("LFS pointer")
    } else if paths.any(is_packed) || PACKED.iter().any(|start| bytes.starts_with(start)) {
        Some("compressed")
    } else if whole {
        None
    } else {
        Some("binary or not Unicode")
    };
    (text, gap)
}

/// The text of UTF-16 bytes, and whether every one of them is a part of it.
fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> (String, bool) {
    let (units, rest) = bytes.as_chunks::<2>();
    let mut whole = rest.is_empty();
    let text = char::decode_utf16(units.iter().copied().map(unit))
        .map(|found| {
            let found = found.unwrap_or(char::REPLACEMENT_CHARACTER);
            whole &= !matches!(found, '\0' | char::REPLACEMENT_CHARACTER);
            found
        })
        .collect();
    (text, whole)
}

/// The text of a file: UTF-8, UTF-16 or UTF-32 as text, anything else with NUL bytes as its printable runs; and whether
/// the file is Unicode text from end to end.
fn decoded(bytes: &[u8]) -> (String, bool) {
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
        // one byte left of every four: nothing but ASCII was there
        let whole = wide && kept.is_ascii() && kept.len().saturating_mul(4) == bytes.len();
        return (String::from_utf8_lossy(&kept).into_owned(), whole);
    }
    match bytes {
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, u16::from_be_bytes),
        _ if all == 0 => {
            let whole = std::str::from_utf8(bytes).is_ok();
            return (String::from_utf8_lossy(bytes).into_owned(), whole);
        }
        _ => {}
    }
    let half = bytes.len() / 2;
    let (even, odd) = (zeros(0, 2), zeros(1, 2));
    let mostly = |count: usize| count.saturating_mul(10) > half.saturating_mul(3);
    let hardly = |count: usize| count.saturating_mul(10) < half;
    let guessed = if mostly(odd) && hardly(even) {
        Some(utf16(bytes, u16::from_le_bytes))
    } else if mostly(even) && hardly(odd) {
        Some(utf16(bytes, u16::from_be_bytes))
    } else {
        None
    };
    if let Some((text, whole)) = guessed {
        let odd = |c: char| c.is_control() && !matches!(c, '\t' | '\n' | '\r');
        let whole = whole && !text.contains(odd);
        return (text, whole);
    }
    (runs(bytes), false)
}

/// The printable runs of a binary file, one a line.
fn runs(bytes: &[u8]) -> String {
    let runs: Vec<String> = bytes
        .split(|byte| !(byte.is_ascii_graphic() || *byte == b' ' || *byte == b'\t'))
        .filter(|run| run.len() >= MIN_RUN)
        .map(|run| String::from_utf8_lossy(run).into_owned())
        .collect();
    runs.join("\n")
}

/// Whether the file at this path holds its text compressed, by its name.
fn is_packed(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "zip"
                    | "gz"
                    | "tgz"
                    | "bz2"
                    | "xz"
                    | "lzma"
                    | "br"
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

/// The next `count` bytes, cut off the front.
fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (head, rest) = bytes.split_at_checked(count)?;
    *bytes = rest;
    Some(head)
}

/// The next four bytes as a length, the high byte first (PNG) or last (icons).
fn length(bytes: &mut &[u8], unit: fn([u8; 4]) -> u32) -> Option<usize> {
    let four = take(bytes, 4)?.first_chunk::<4>()?;
    usize::try_from(unit(*four)).ok()
}

/// The texts of a PNG picture; `None` when it has a part that is compressed, unknown, cut or after its end. The pixels
/// themselves are not looked at.
fn png(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes.strip_prefix(PNG)?;
    let mut text = runs(bytes);
    loop {
        let size = length(&mut rest, u32::from_be_bytes)?;
        let kind = take(&mut rest, 4)?.first_chunk::<4>()?;
        let data = take(&mut rest, size)?;
        take(&mut rest, 4)?;
        match kind {
            b"IEND" => return (data.is_empty() && rest.is_empty()).then_some(text),
            b"IDAT" | b"fdAT" => {}
            b"fcTL" if size == 26 => {}
            b"PLTE" if size <= 768 => {}
            b"tEXt" => {
                text.push('\n');
                text.push_str(&png_text(data)?);
            }
            b"iTXt" => {
                // keyword, NUL, compressed or not, method, language, NUL, keyword again, NUL, text
                let start = data.iter().position(|byte| *byte == 0)?;
                if data.get(start + 1) != Some(&0) {
                    return None;
                }
                text.push('\n');
                text.push_str(&std::str::from_utf8(data).ok()?.replace('\0', "\n"));
            }
            _ if PLAIN_CHUNKS.contains(&kind) && size <= MAX_PLAIN => {}
            _ => return None,
        }
    }
}

/// A `tEXt` chunk, Latin-1 by the book and often UTF-8; `None` for a profile that `ImageMagick` writes there as hex.
fn png_text(data: &[u8]) -> Option<String> {
    if data.starts_with(b"Raw profile") {
        return None;
    }
    let text = std::str::from_utf8(data).map_or_else(
        |_| data.iter().copied().map(char::from).collect(),
        str::to_owned,
    );
    Some(text.replace('\0', "\n"))
}

/// The texts of an icon whose pictures fill it to its end; `None` for anything else.
fn icon(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes
        .strip_prefix(b"\0\0\x01\0")
        .or_else(|| bytes.strip_prefix(b"\0\0\x02\0"))?;
    let count = u16::from_le_bytes(*take(&mut rest, 2)?.first_chunk::<2>()?);
    let mut places = Vec::new();
    for _ in 0..count {
        take(&mut rest, 8)?;
        let size = length(&mut rest, u32::from_le_bytes)?;
        let start = length(&mut rest, u32::from_le_bytes)?;
        places.push((start, size));
    }
    places.sort_unstable();
    let mut end = bytes.len() - rest.len();
    let mut texts = String::new();
    for (start, size) in places {
        if start != end {
            return None;
        }
        end = start.checked_add(size)?;
        let picture = bytes.get(start..end)?;
        if !is_bitmap(picture) {
            texts.push('\n');
            texts.push_str(&png(picture)?);
        }
    }
    (count > 0 && end == bytes.len()).then_some(texts)
}

/// Whether these bytes are one uncompressed bitmap of an icon, no more and no less.
fn is_bitmap(mut bytes: &[u8]) -> bool {
    let full = bytes.len();
    let expected = || -> Option<usize> {
        let unit = u32::from_le_bytes;
        if length(&mut bytes, unit)? != 40 {
            return None;
        }
        let width = length(&mut bytes, unit)?;
        // the picture and its mask, one above the other
        let height = length(&mut bytes, unit)? / 2;
        let planes_and_bits = length(&mut bytes, unit)?;
        let bits = planes_and_bits >> 16;
        let compression = length(&mut bytes, unit)?;
        take(&mut bytes, 12)?;
        let used = length(&mut bytes, unit)?;
        if compression != 0 || !matches!(bits, 1 | 4 | 8 | 24 | 32) {
            return None;
        }
        let colors = match (used, bits) {
            (_, 24 | 32) => 0,
            (0, _) => 1 << bits,
            _ => used,
        };
        let row = |bits: usize| Some(width.checked_mul(bits)?.div_ceil(32) * 4);
        let rows = height.checked_mul(row(bits)?.checked_add(row(1)?)?)?;
        colors.checked_mul(4)?.checked_add(40)?.checked_add(rows)
    };
    let mut expected = expected;
    expected() == Some(full)
}
