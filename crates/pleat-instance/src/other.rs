//! Other systems (best effort, spec D-016): no endpoint, so each launch
//! runs on its own.

use std::io;

pub type Connection = std::net::TcpStream;

#[allow(dead_code, reason = "the other platforms construct them")]
pub enum Connected {
    Own(Connection),
    OtherUser,
    Gone,
}

#[derive(Debug)]
pub struct Listener;

impl Listener {
    #[allow(clippy::unnecessary_wraps)]
    pub fn bind(_: &str) -> io::Result<Option<Self>> {
        Ok(Some(Self))
    }

    pub fn serve(self, _: impl Fn(Connection) -> io::Result<()>) {}
}

pub fn connect(_: &str) -> io::Result<Connected> {
    Ok(Connected::Gone)
}

#[allow(clippy::unnecessary_wraps)]
pub fn finish(_: &Connection) -> io::Result<()> {
    Ok(())
}
