//! The process that decodes one picture. It gets the file's bytes on its
//! standard input and answers on its standard output: the byte 0, the columns
//! and rows as `u32`, the width and height as `f32`, all little-endian, and
//! the pixels; or the byte 1 and a reason.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use image::{Frame, RgbaImage};

use crate::Picture;
use crate::decode::{Decoded, Space, decode as decode_here};
use pleat_strings::images as strings;

/// The first argument of a process of Pleat that decodes one picture. The
/// width and the scale of its [`Space`] follow.
pub const DECODER: &str = "--decode-image";

/// How long the decoder works on one picture.
pub const TIME_LIMIT: Duration = Duration::from_secs(5);

/// The most memory that it takes, where it can tell: on Linux.
const MOST_MEMORY: u64 = 512 * 1024 * 1024;

/// How often it looks at both.
const WATCH: Duration = Duration::from_millis(20);

/// Its exit codes when it reached a limit.
const TOO_LONG: u8 = 3;
const TOO_MUCH: u8 = 4;

/// The stack of the thread that decodes: an SVG is up to 1,024 elements deep.
const STACK: usize = 64 * 1024 * 1024;

const HEADER: usize = 17;
const MOST_ANSWER: u64 = 64 * 1024 * 1024;

/// Decodes `bytes` in a process of `program`.
pub fn decode(program: &Path, bytes: &[u8], space: Space) -> Result<Picture, String> {
    let mut command = Command::new(program);
    command
        .arg(DECODER)
        .args([space.width.to_string(), space.scale.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let stopped = |error: &io::Error| strings::cannot_run_decoder(error);
    let mut decoder = command.spawn().map_err(|error| stopped(&error))?;
    let answer = ask(&mut decoder, bytes);
    if answer.is_err() {
        decoder.kill().ok();
    }
    // Always, so no ended process stays behind.
    let status = decoder.wait().map_err(|error| stopped(&error))?;
    let answer = answer.map_err(|error| stopped(&error))?;
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    match code {
        Some(0) => read(&answer).unwrap_or_else(|| Err(strings::NO_ANSWER.to_owned())),
        Some(TOO_LONG) => Err(strings::TOO_LONG.to_owned()),
        Some(TOO_MUCH) => Err(strings::TOO_MUCH_MEMORY.to_owned()),
        _ => Err(strings::DECODER_FAILED.to_owned()),
    }
}

/// Gives the decoder the bytes and reads what it answers until it ends. It
/// does not take longer than its time limit.
fn ask(decoder: &mut Child, bytes: &[u8]) -> io::Result<Vec<u8>> {
    if let Some(mut input) = decoder.stdin.take() {
        // One that ended early does not take it, and its exit code says why.
        input.write_all(bytes).ok();
    }
    let mut answer = Vec::new();
    if let Some(output) = decoder.stdout.take() {
        output.take(MOST_ANSWER).read_to_end(&mut answer)?;
    }
    Ok(answer)
}

/// The picture or the reason in an answer, if it is one.
fn read(answer: &[u8]) -> Option<Result<Picture, String>> {
    if let Some(reason) = answer.strip_prefix(&[1]) {
        return Some(Err(String::from_utf8_lossy(reason).into_owned()));
    }
    let (header, pixels) = answer.split_at_checked(HEADER)?;
    let word = |at: usize| header.get(at..at + 4)?.try_into().ok();
    let columns = u32::from_le_bytes(word(1)?);
    let rows = u32::from_le_bytes(word(5)?);
    // It has the size of the header only if it is complete.
    let size = (u64::from(columns) * u64::from(rows)).checked_mul(4)?;
    if header[0] != 0 || size != pixels.len() as u64 {
        return None;
    }
    let buffer = RgbaImage::from_raw(columns, rows, pixels.to_vec())?;
    Some(Ok(Picture {
        frame: Frame::new(buffer),
        width: f32::from_le_bytes(word(9)?),
        height: f32::from_le_bytes(word(13)?),
    }))
}

/// Decodes one picture for the process that started this one. `arguments` are
/// those after [`DECODER`].
pub fn run_decoder(arguments: impl Iterator<Item = OsString>) -> ExitCode {
    let start = Instant::now();
    thread::spawn(move || watch(start));
    let numbers: Option<Vec<f32>> = arguments
        .map(|argument| argument.to_str()?.parse().ok())
        .collect();
    let Some(&[width, scale]) = numbers.as_deref() else {
        eprintln!("usage: {DECODER} <width> <scale>, with the file on standard input");
        return ExitCode::from(2);
    };
    let decoding = thread::Builder::new().stack_size(STACK).spawn(move || {
        let mut bytes = Vec::new();
        let read = io::stdin().lock().read_to_end(&mut bytes);
        read.map_err(|error| error.to_string())?;
        decode_here(&bytes, Space { width, scale })
    });
    let Ok(Ok(result)) = decoding.map(thread::JoinHandle::join) else {
        return ExitCode::FAILURE;
    };
    match io::stdout().lock().write_all(&answer(result)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn answer(result: Result<Decoded, String>) -> Vec<u8> {
    match result {
        Ok(picture) => {
            let mut answer = Vec::with_capacity(HEADER + picture.pixels.len());
            answer.push(0);
            answer.extend(picture.columns.to_le_bytes());
            answer.extend(picture.rows.to_le_bytes());
            answer.extend(picture.width.to_le_bytes());
            answer.extend(picture.height.to_le_bytes());
            answer.extend(picture.pixels);
            answer
        }
        Err(reason) => [&[1], reason.as_bytes()].concat(),
    }
}

/// Ends this process when it reaches a limit. Nobody else has to: also when
/// Pleat has ended, no decoder stays behind.
fn watch(start: Instant) {
    loop {
        thread::sleep(WATCH);
        if start.elapsed() > TIME_LIMIT {
            std::process::exit(TOO_LONG.into());
        }
        if memory().is_some_and(|memory| memory > MOST_MEMORY) {
            std::process::exit(TOO_MUCH.into());
        }
    }
}

/// The bytes of memory that this process has, if the system says so in a file.
fn memory() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kilobytes: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
    Some(kilobytes * 1024)
}

#[cfg(test)]
mod tests {
    use pleat_fixtures::Damage;

    use super::{answer, read};
    use crate::decode::Decoded;

    #[test]
    fn an_answer_is_a_whole_picture_or_a_reason() {
        let decoded = Decoded {
            columns: 2,
            rows: 1,
            width: 1.,
            height: 0.5,
            pixels: (0..8).collect(),
        };
        let bytes = answer(Ok(decoded));
        let picture = read(&bytes).and_then(Result::ok);
        let picture = picture.unwrap_or_else(|| panic!("no picture"));
        assert_eq!(picture.frame.buffer().dimensions(), (2, 1));
        assert_eq!(picture.frame.buffer().as_raw(), &[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!((picture.width, picture.height), (1., 0.5));
        for end in 0..bytes.len() {
            assert!(read(&bytes[..end]).is_none(), "{end}");
        }
        assert!(read(&[bytes, vec![0]].concat()).is_none());
        let reason = read(&answer(Err("no".to_owned()))).and_then(Result::err);
        assert_eq!(reason.as_deref(), Some("no"));
    }

    /// AC-044: a decoder that a file took over can answer anything.
    #[test]
    fn a_damaged_answer_is_refused_or_a_whole_picture() {
        let decoded = Decoded {
            columns: 4,
            rows: 3,
            width: 1.,
            height: 0.5,
            pixels: (0..48).collect(),
        };
        let bytes = answer(Ok(decoded));
        let mut taken = 0;
        for seed in 0..20_000 {
            let damaged = Damage::new(seed, &["\0", "\0\0\0\0", "\u{1}"]).bytes(&bytes);
            let Some(Ok(picture)) = read(&damaged) else {
                continue;
            };
            taken += 1;
            let (columns, rows) = picture.frame.buffer().dimensions();
            let size = picture.frame.buffer().as_raw().len();
            assert_eq!(size as u64, u64::from(columns) * u64::from(rows) * 4);
        }
        assert!(taken > 200, "{taken} taken");
        // The size does not fit 64 bits.
        let mut huge = bytes;
        huge[1..9].fill(0xff);
        assert!(read(&huge).is_none());
    }
}
