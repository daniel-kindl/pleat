//! Linux: an abstract Unix domain socket. Its name lives in the kernel, not
//! in the file system, and anyone may connect to it or bind it first, so
//! each side checks the other one's user.

use std::io;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::time::Duration;

/// How long a launch may take to send its request.
const REQUEST_LIMIT: Duration = Duration::from_secs(5);

pub type Connection = UnixStream;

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
                stream.set_read_timeout(Some(REQUEST_LIMIT))?;
                handle(stream)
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
        Ok(Connected::Own(stream))
    } else {
        Ok(Connected::OtherUser)
    }
}

/// The answer was sent: a socket delivers it after it closes.
#[allow(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
pub fn finish(_: &Connection) -> io::Result<()> {
    Ok(())
}
