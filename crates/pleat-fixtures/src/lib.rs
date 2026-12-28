//! Deterministic, seeded generator for the Pleat benchmark fixtures.
//!
//! The spec (§5, benchmark protocol) requires a versioned, seeded generator
//! (`fixtures-v1`) whose large fixtures are not committed. The same version and
//! seed give byte-identical output on every platform. A change to the output
//! for a given seed needs a new fixture version.
//!
//! Format of `fixtures-v1`: every line is exactly `line_bytes` bytes, LF
//! included. The text before the LF is lowercase ASCII words separated by
//! single spaces, with no leading or trailing space. ASCII is a subset of
//! UTF-8, so the byte and line counts are exact. Randomness comes from
//! `SplitMix64`, seeded from the seed and the fixture's stream number.

mod damage;

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub use damage::Damage;

/// Version of the fixture format. Part of every file name and the manifest.
pub const VERSION: &str = "fixtures-v1";

/// Seed used when none is given.
pub const DEFAULT_SEED: u64 = 1;

/// File name of the manifest, in `sha256sum` format.
pub const MANIFEST_NAME: &str = "fixtures-v1.sha256";

/// One fixture: a UTF-8 LF text file of `lines` lines, each exactly
/// `line_bytes` bytes long including the LF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixtureSpec {
    /// File name, unique within a version. It also selects the random stream,
    /// so two fixtures with the same seed differ.
    pub name: &'static str,
    /// Number of lines. Every line ends with LF.
    pub lines: u64,
    /// Bytes per line, including the LF. At least 2.
    pub line_bytes: u64,
}

impl FixtureSpec {
    /// Total size of the fixture in bytes.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.lines * self.line_bytes
    }
}

/// The fixtures that the benchmark protocol (spec §5) names.
pub const PROTOCOL_FIXTURES: [FixtureSpec; 3] = [
    // "Open 100 MB file": 100,000,000 bytes, 100-byte lines.
    FixtureSpec {
        name: "fixtures-v1-100mb.txt",
        lines: 1_000_000,
        line_bytes: 100,
    },
    // Keystroke-to-display: 10,000-line fixture.
    FixtureSpec {
        name: "fixtures-v1-10k-lines.txt",
        lines: 10_000,
        line_bytes: 100,
    },
    // Scrolling: 100,000-line fixture.
    FixtureSpec {
        name: "fixtures-v1-100k-lines.txt",
        lines: 100_000,
        line_bytes: 100,
    },
];

/// `SplitMix64` (Steele, Lea and Flood, 2014). Small, fast and fully specified,
/// so the output never depends on a dependency's version.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    /// A value in `0..bound`. The modulo bias is irrelevant for fixture text.
    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

/// FNV-1a of the fixture name: the stream number that separates fixtures.
fn stream(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Fills `line` (without the LF) with words of 1 to 10 lowercase letters,
/// separated by single spaces, with no leading or trailing space.
fn fill_line(random: &mut SplitMix64, line: &mut [u8]) {
    let last = line.len() - 1;
    let mut word_left = 1 + random.below(10);
    for (index, byte) in line.iter_mut().enumerate() {
        if word_left == 0 && index != last {
            *byte = b' ';
            word_left = 1 + random.below(10);
        } else {
            *byte = b'a' + u8::try_from(random.below(26)).unwrap_or(0);
            word_left = word_left.saturating_sub(1);
        }
    }
}

/// Writes the fixture for `spec` and `seed` to `out` and returns its SHA-256.
///
/// # Errors
///
/// Returns the error of `out`, or `InvalidInput` when `line_bytes` is below 2
/// or does not fit in memory.
pub fn write_fixture<W: Write>(spec: &FixtureSpec, seed: u64, out: &mut W) -> io::Result<[u8; 32]> {
    let line_bytes = usize::try_from(spec.line_bytes)
        .ok()
        .filter(|&bytes| bytes >= 2)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "line_bytes must be at least 2")
        })?;
    let mut random = SplitMix64(seed ^ stream(spec.name));
    let mut hasher = Sha256::new();
    let mut line = vec![0; line_bytes];
    line[line_bytes - 1] = b'\n';
    for _ in 0..spec.lines {
        fill_line(&mut random, &mut line[..line_bytes - 1]);
        out.write_all(&line)?;
        hasher.update(&line);
    }
    Ok(hasher.finalize().into())
}

/// Writes every fixture in `specs` to `dir`, then the manifest
/// [`MANIFEST_NAME`] with one `sha256sum` line per fixture, in order.
/// Returns the manifest path.
///
/// # Errors
///
/// Returns the first I/O error.
pub fn generate_all(specs: &[FixtureSpec], dir: &Path, seed: u64) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let mut manifest = String::new();
    for spec in specs {
        let mut file = BufWriter::new(File::create(dir.join(spec.name))?);
        let hash = write_fixture(spec, seed, &mut file)?;
        file.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        manifest.push_str(&to_hex(&hash));
        manifest.push_str("  ");
        manifest.push_str(spec.name);
        manifest.push('\n');
    }
    let path = dir.join(MANIFEST_NAME);
    fs::write(&path, manifest)?;
    Ok(path)
}

/// Lowercase hexadecimal form of a SHA-256 hash.
#[must_use]
pub fn to_hex(hash: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in hash {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

#[cfg(test)]
mod tests;
