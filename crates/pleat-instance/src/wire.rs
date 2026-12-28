//! What crosses the endpoint: a request, the number of paths and each path
//! with its length, then an answer, a byte and a message with its length.
//! Numbers are little-endian u32s. Paths are the OS's own bytes (UTF-16LE
//! on Windows), so a name that is not valid Unicode arrives as it is.
//! A change here needs a new version in the endpoint's name.

use pleat_strings::instance as strings;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The most paths of one request.
const MOST_PATHS: u32 = 1024;
/// The most bytes of one path. Windows paths have at most 32,767 UTF-16
/// units, Linux ones 4,096 bytes.
const MOST_BYTES: u32 = 64 * 1024;
/// The most bytes of a message. An answer must fit the buffer of a Windows
/// pipe (`pleat_os::create_pipe`), so that sending it never waits for the launch.
const MOST_MESSAGE: usize = 8 * 1024;

const OPENED: u8 = 0;
const REFUSED: u8 = 1;

#[cfg(windows)]
pub fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_from(bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(invalid(strings::HALF_A_UNIT));
    }
    let units: Vec<u16> = units.iter().copied().map(u16::from_le_bytes).collect();
    Ok(std::ffi::OsString::from_wide(&units).into())
}

#[cfg(unix)]
pub fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
fn path_from(bytes: &[u8]) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_vec(bytes.to_vec()).into())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// The bytes of a request for `files`.
pub fn request(files: &[PathBuf]) -> io::Result<Vec<u8>> {
    let count = u32::try_from(files.len())
        .ok()
        .filter(|&count| count <= MOST_PATHS)
        .ok_or_else(|| invalid(strings::TOO_MANY_FILES))?;
    let mut bytes = count.to_le_bytes().to_vec();
    for file in files {
        let path = path_bytes(file);
        let length = u32::try_from(path.len())
            .ok()
            .filter(|&length| length <= MOST_BYTES)
            .ok_or_else(|| invalid(strings::PATH_TOO_LONG))?;
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(&path);
    }
    Ok(bytes)
}

pub fn read_request(from: &mut impl Read) -> io::Result<Vec<PathBuf>> {
    let count = read_number(from)?;
    if count > MOST_PATHS {
        return Err(invalid(strings::TOO_MANY_FILES));
    }
    (0..count)
        .map(|_| {
            let path = path_from(&read_bytes(from)?)?;
            if path.is_absolute() {
                Ok(path)
            } else {
                // Relative to which folder? The launch makes them absolute.
                Err(invalid(strings::PATH_NOT_ABSOLUTE))
            }
        })
        .collect()
}

/// The bytes of an answer.
pub fn answer(result: &Result<(), String>) -> Vec<u8> {
    let (kind, message) = match result {
        Ok(()) => (OPENED, ""),
        Err(message) => (REFUSED, message.as_str()),
    };
    let end = message.floor_char_boundary(MOST_MESSAGE);
    let message = &message.as_bytes()[..end];
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&u32::try_from(end).unwrap_or(0).to_le_bytes());
    bytes.extend_from_slice(message);
    bytes
}

pub fn read_answer(from: &mut impl Read) -> io::Result<Result<(), String>> {
    let mut kind = [0];
    from.read_exact(&mut kind)?;
    let message = String::from_utf8_lossy(&read_bytes(from)?).into_owned();
    match kind[0] {
        OPENED => Ok(Ok(())),
        REFUSED => Ok(Err(message)),
        _ => Err(invalid(strings::UNKNOWN_ANSWER)),
    }
}

fn read_number(from: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0; 4];
    from.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_bytes(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let length = read_number(from)?;
    if length > MOST_BYTES {
        return Err(invalid(strings::TOO_MANY_BYTES));
    }
    let mut bytes = vec![0; length as usize];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use pleat_fixtures::Damage;

    use super::{answer, read_answer, read_request, request};

    #[test]
    fn a_request_and_an_answer_arrive_as_they_were() -> std::io::Result<()> {
        let files = [
            std::path::absolute("a b.txt")?,
            std::path::absolute("ž/🐎")?,
        ];
        assert_eq!(read_request(&mut request(&files)?.as_slice())?, files);
        assert_eq!(
            read_request(&mut request(&[])?.as_slice())?,
            Vec::<std::path::PathBuf>::new()
        );
        for result in [Ok(()), Err("cannot open ž".to_owned())] {
            assert_eq!(read_answer(&mut answer(&result).as_slice())?, result);
        }
        Ok(())
    }

    #[test]
    fn a_long_message_is_cut_at_a_character() -> std::io::Result<()> {
        // 3 bytes each: the limit falls inside one.
        let long = "€".repeat(4000);
        let bytes = answer(&Err(long.clone()));
        assert!(bytes.len() <= 5 + super::MOST_MESSAGE);
        let read = read_answer(&mut bytes.as_slice())?;
        assert_eq!(read, Err("€".repeat(super::MOST_MESSAGE / 3)));
        Ok(())
    }

    #[test]
    fn a_cut_off_relative_or_huge_request_is_an_error() -> std::io::Result<()> {
        let whole = request(&[std::path::absolute("a.txt")?])?;
        for end in 0..whole.len() {
            assert!(read_request(&mut &whole[..end]).is_err(), "{end}");
        }
        assert!(read_request(&mut request(&["a.txt".into()])?.as_slice()).is_err());
        assert!(read_request(&mut [0xff; 64].as_slice()).is_err());
        let path = [1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff];
        assert!(read_request(&mut path.as_slice()).is_err());
        Ok(())
    }

    /// AC-044: another process of the user can write anything to the endpoint.
    #[test]
    fn a_damaged_request_or_answer_is_refused_or_reads_back() -> std::io::Result<()> {
        let files = [
            std::path::absolute("a b.txt")?,
            std::path::absolute("ž/🐎")?,
        ];
        let whole = request(&files)?;
        let refusal = answer(&Err("cannot open ž".to_owned()));
        let parts = ["\0", "\0\0\0\0", "/", "é"];
        let (mut requests, mut answers) = (0, 0);
        for seed in 0..20_000 {
            let damaged = Damage::new(seed, &parts).bytes(&whole);
            if let Ok(read) = read_request(&mut damaged.as_slice()) {
                requests += 1;
                assert!(read.iter().all(|path| path.is_absolute()), "seed {seed}");
                let again = read_request(&mut request(&read)?.as_slice())?;
                assert_eq!(again, read, "seed {seed}");
            }
            let damaged = Damage::new(seed, &parts).bytes(&refusal);
            if let Ok(read) = read_answer(&mut damaged.as_slice()) {
                answers += 1;
                let again = read_answer(&mut answer(&read).as_slice())?;
                assert_eq!(again, read, "seed {seed}");
            }
        }
        assert!(requests > 200 && answers > 200, "{requests}, {answers}");
        Ok(())
    }
}
