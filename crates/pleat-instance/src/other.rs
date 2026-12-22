//! Other systems (best effort, spec D-016): no endpoint, so each launch
//! runs on its own.

use std::io::{self, Read, Write};
use std::time::Instant;

/// Never made.
pub enum Connection {}

impl Connection {
    pub fn set_deadline(&mut self, _: Instant) {}

    #[allow(clippy::unnecessary_wraps, clippy::unused_self)]
    pub fn finish(self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Connection {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for Connection {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[allow(dead_code, reason = "the other platforms construct them")]
pub enum Connected {
    Own(Connection),
    OtherUser,
    Gone,
}

#[derive(Debug)]
pub struct Listener;

impl Listener {
    #[allow(clippy::unnecessary_wraps, clippy::unused_self)]
    pub fn bind(_: &str) -> io::Result<Option<Self>> {
        Ok(Some(Self))
    }

    pub fn serve(self, _: impl Fn(Connection) -> io::Result<()>) {}
}

pub fn connect(_: &str) -> io::Result<Connected> {
    Ok(Connected::Gone)
}
