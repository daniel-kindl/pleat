//! Windows: a named pipe. Its first instance is the lock, and its access
//! list lets only this user open it. Another user could still create the
//! pipe first, so a launch checks the pipe's owner.

use std::fs::File;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// `ERROR_PIPE_BUSY`: every instance of the pipe has a client.
const PIPE_BUSY: i32 = 231;

/// How often a wait with a deadline looks at the pipe: a blocked read or
/// flush cannot be given up.
const LOOK: Duration = Duration::from_millis(5);

pub struct Connection {
    pipe: File,
    /// When reads and [`Self::finish`] give up. The launch has none: it
    /// waits on another thread. A write needs none: an answer fits the
    /// pipe's buffer.
    deadline: Option<Instant>,
}

impl Connection {
    pub fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = Some(deadline);
    }

    /// Waits until the launch has read the answer and closed its end:
    /// closing the pipe before would drop what it has not read.
    pub fn finish(self) -> io::Result<()> {
        while let Some(deadline) = self.deadline {
            match pleat_os::bytes_waiting(&self.pipe) {
                Ok(_) => std::thread::sleep(super::time_left(deadline)?.min(LOOK)),
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => break,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            while pleat_os::bytes_waiting(&self.pipe)? == 0 {
                std::thread::sleep(super::time_left(deadline)?.min(LOOK));
            }
        }
        self.pipe.read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.pipe.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        // Not a flush of the pipe, which would wait for the reader.
        Ok(())
    }
}

pub enum Connected {
    Own(Connection),
    OtherUser,
    Gone,
}

#[derive(Debug)]
pub struct Listener {
    name: String,
    /// The instance that waits for the next client.
    pipe: File,
}

impl Listener {
    /// Creates the pipe; None when a process holds it.
    pub fn bind(name: &str) -> io::Result<Option<Self>> {
        match pleat_os::create_pipe(name, true) {
            Ok(pipe) => Ok(Some(Self {
                name: name.to_owned(),
                pipe,
            })),
            Err(error) if is_held(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Gives each connection to `handle`, for ever. The next instance exists
    /// before the connected one goes, so the name is never free.
    pub fn serve(mut self, handle: impl Fn(Connection) -> io::Result<()>) {
        loop {
            let connected = pleat_os::wait_for_client(&self.pipe);
            let next = loop {
                match pleat_os::create_pipe(&self.name, false) {
                    Ok(next) => break next,
                    Err(error) => {
                        eprintln!("pleat: cannot wait for another launch: {error}");
                        std::thread::sleep(super::RETRY);
                    }
                }
            };
            let pipe = std::mem::replace(&mut self.pipe, next);
            // An error here is a client that came and went.
            if connected.is_ok()
                && let Err(error) = handle(Connection {
                    pipe,
                    deadline: None,
                })
            {
                eprintln!("pleat: cannot take a second launch: {error}");
            }
        }
    }
}

fn is_held(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(PIPE_BUSY)
}

pub fn connect(name: &str) -> io::Result<Connected> {
    let pipe = match pleat_os::open_pipe(name) {
        Ok(pipe) => pipe,
        // Gone, or between two clients: the launch tries again.
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(PIPE_BUSY) =>
        {
            return Ok(Connected::Gone);
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return Ok(Connected::OtherUser);
        }
        Err(error) => return Err(error),
    };
    if pleat_os::is_own_pipe(&pipe)? {
        Ok(Connected::Own(Connection {
            pipe,
            deadline: None,
        }))
    } else {
        Ok(Connected::OtherUser)
    }
}
