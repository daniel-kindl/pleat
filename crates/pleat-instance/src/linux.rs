//! Linux: an abstract Unix domain socket. Its name lives in the kernel, not
//! in the file system, and anyone may connect to it or bind it first, so
//! each side checks the other one's user.

use std::io::{self, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::time::Instant;

pub struct Connection {
    stream: UnixStream,
    /// When reads and writes give up. The launch has none: it waits on
    /// another thread.
    deadline: Option<Instant>,
}

impl Connection {
    pub fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = Some(deadline);
    }

    /// The answer was sent: a socket delivers it after it closes.
    #[allow(
        clippy::unnecessary_wraps,
        clippy::unused_self,
        reason = "on Windows it waits and can fail"
    )]
    pub fn finish(self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = super::time_left(deadline)?;
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let left = super::time_left(deadline)?;
            self.stream.set_write_timeout(Some(left))?;
        }
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

pub enum Connected {
    Own(Connection),
    OtherUser,
    Gone,
}

#[derive(Debug)]
pub struct Listener(UnixListener);

impl Listener {
    /// Binds the endpoint; None when a process holds it.
    pub fn bind(name: &str) -> io::Result<Option<Self>> {
        let address = SocketAddr::from_abstract_name(name)?;
        match UnixListener::bind_addr(&address) {
            Ok(listener) => Ok(Some(Self(listener))),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Gives each connection of this user to `handle`, for ever. Another
    /// user's is closed before a byte is read or sent.
    pub fn serve(self, handle: impl Fn(Connection) -> io::Result<()>) {
        loop {
            let taken = self.0.accept().and_then(|(stream, _)| {
                if !pleat_os::is_own_user(&stream)? {
                    eprintln!("pleat: refused a connection of another user");
                    return Ok(());
                }
                handle(Connection {
                    stream,
                    deadline: None,
                })
            });
            if let Err(error) = taken {
                eprintln!("pleat: cannot take a second launch: {error}");
                // Such as too many open files: not in a tight loop.
                std::thread::sleep(super::RETRY);
            }
        }
    }
}

pub fn connect(name: &str) -> io::Result<Connected> {
    let address = SocketAddr::from_abstract_name(name)?;
    let stream = match UnixStream::connect_addr(&address) {
        Ok(stream) => stream,
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            return Ok(Connected::Gone);
        }
        Err(error) => return Err(error),
    };
    // The user that listens, before the first byte goes out.
    if pleat_os::is_own_user(&stream)? {
        Ok(Connected::Own(Connection {
            stream,
            deadline: None,
        }))
    } else {
        Ok(Connected::OtherUser)
    }
}
