//! One Pleat process per installation (spec R-047, plan increment 8f),
//! without a UI: a local endpoint named after the installation folder.
//!
//! Binding the endpoint is the lock. The first launch binds it and serves;
//! a later one finds it bound, sends its files to the running process and
//! ends. The OS releases the endpoint when the process ends, however it
//! ends, so there is no lock file, and a read-only installation works.
//!
//! Only the same user gets anything. On Linux the endpoint is an abstract
//! Unix domain socket, and both sides check the other one's user before the
//! first byte. On Windows it is a named pipe that only the user can open,
//! and the launch checks its owner before the first byte.

use std::fmt::{self, Write as _};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
mod wire;

/// The first part of every endpoint's name, with the version of the
/// protocol in [`wire`].
const PREFIX: &str = "pleat-1-";

/// How long a launch waits before it looks again at an endpoint whose
/// process is ending.
const RETRY: Duration = Duration::from_millis(50);

/// How long the running process waits for a launch to send its request, and
/// again for it to take the answer.
const PEER_LIMIT: Duration = Duration::from_secs(2);

/// How many launches are served at once. More are closed unread, and try
/// again.
const MOST_CONNECTIONS: usize = 64;

/// The endpoint of one installation.
#[derive(Clone, Debug)]
pub struct Endpoint {
    name: String,
}

/// What a launch turned out to be.
#[derive(Debug)]
pub enum Launch {
    /// No other process runs from this installation: this one does now.
    First(Server),
    /// The running process took the files.
    Forwarded,
}

/// Why a launch neither runs nor was forwarded.
#[derive(Debug)]
pub enum Error {
    /// Another user holds this installation's endpoint.
    OtherUser,
    /// The running process could not open the files; what it said.
    Refused(String),
    /// The running process did not answer in time.
    NoAnswer,
    /// The endpoint could not be bound or reached.
    Endpoint(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherUser => {
                formatter.write_str("another user runs Pleat from this installation")
            }
            Self::Refused(message) => formatter.write_str(message),
            Self::NoAnswer => formatter
                .write_str("Pleat already runs from this installation, but does not answer"),
            Self::Endpoint(error) => write!(
                formatter,
                "cannot reach the Pleat that runs from this installation: {error}"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// How an attempt to forward ended, if not with an [`Error`].
#[derive(Debug)]
enum Attempt {
    Done,
    /// The process that held the endpoint is ending or gone.
    Gone,
}

impl Endpoint {
    /// The endpoint of the installation in `folder`: the hash of its
    /// canonical path, so every spelling of it and every link to it gives
    /// the same one, in every version of Pleat.
    ///
    /// # Errors
    ///
    /// Fails when the folder's canonical path cannot be found.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = std::fs::canonicalize(folder)?;
        let mut name = PREFIX.to_owned();
        for byte in Sha256::digest(wire::path_bytes(&folder)) {
            // Writing to a string does not fail.
            let _ = write!(name, "{byte:02x}");
        }
        Ok(Self { name })
    }

    /// The endpoint's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Becomes the running process of the installation, or forwards `files`,
    /// which must be absolute paths, to the one that runs. A process that
    /// ends meanwhile is waited for, up to `limit`.
    ///
    /// # Errors
    ///
    /// Fails when another user holds the endpoint, when the running process
    /// cannot open the files, and when it does not answer within `limit`.
    pub fn launch(&self, files: &[PathBuf], limit: Duration) -> Result<Launch, Error> {
        let request = wire::request(files).map_err(Error::Endpoint)?;
        let deadline = Instant::now() + limit;
        loop {
            if let Some(server) = self.claim()? {
                return Ok(Launch::First(server));
            }
            match self.forward(request.clone(), deadline)? {
                Attempt::Done => return Ok(Launch::Forwarded),
                Attempt::Gone if Instant::now() < deadline => std::thread::sleep(RETRY),
                Attempt::Gone => return Err(Error::NoAnswer),
            }
        }
    }

    /// Becomes the running process of the installation; None when one runs
    /// already, of this user or another.
    ///
    /// # Errors
    ///
    /// Fails when the endpoint cannot be bound for another reason.
    pub fn claim(&self) -> Result<Option<Server>, Error> {
        let listener = platform::Listener::bind(&self.name).map_err(Error::Endpoint)?;
        Ok(listener.map(|listener| Server { listener }))
    }

    /// Sends `request` to the process that holds the endpoint. The exchange
    /// runs on its own thread, so a process that hangs cannot hold this one
    /// past `deadline`.
    fn forward(&self, request: Vec<u8>, deadline: Instant) -> Result<Attempt, Error> {
        let name = self.name.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("forward".to_owned())
            .spawn(move || {
                sender.send(exchange(&name, &request)).ok();
            })
            .map_err(Error::Endpoint)?;
        let left = deadline.saturating_duration_since(Instant::now());
        receiver.recv_timeout(left).unwrap_or(Err(Error::NoAnswer))
    }
}

/// One connection to the running process: the request, then its answer.
fn exchange(name: &str, request: &[u8]) -> Result<Attempt, Error> {
    let mut connection = match platform::connect(name) {
        Ok(platform::Connected::Own(connection)) => connection,
        Ok(platform::Connected::OtherUser) => return Err(Error::OtherUser),
        Ok(platform::Connected::Gone) => return Ok(Attempt::Gone),
        Err(error) => return Err(Error::Endpoint(error)),
    };
    let answer = io::Write::write_all(&mut connection, request)
        .and_then(|()| wire::read_answer(&mut connection));
    match answer {
        Ok(Ok(())) => Ok(Attempt::Done),
        Ok(Err(message)) => Err(Error::Refused(message)),
        // Closed without an answer: the process ended before it took the
        // files, so another one, or this one, has to.
        Err(error) if is_closed(&error) => Ok(Attempt::Gone),
        Err(error) => Err(Error::Endpoint(error)),
    }
}

/// Whether the other side closed the connection.
fn is_closed(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::NotConnected
    )
}

/// The bound endpoint of the running process. Dropping it, or the end of the
/// process, releases it.
#[derive(Debug)]
pub struct Server {
    listener: platform::Listener,
}

impl Server {
    /// Takes the requests of later launches until the process ends. `handle`
    /// gets each one on a thread of its own, and answers it when the files
    /// are open; the launch waits for that.
    ///
    /// # Errors
    ///
    /// Fails when the thread cannot be started.
    pub fn serve(self, handle: impl Fn(Request) + Send + Sync + 'static) -> io::Result<()> {
        let handle = Arc::new(handle);
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new()
            .name("instance".to_owned())
            .spawn(move || {
                self.listener.serve(move |connection| {
                    let place = Place(Arc::clone(&open));
                    if open.fetch_add(1, Ordering::Relaxed) >= MOST_CONNECTIONS {
                        return Ok(());
                    }
                    let handle = Arc::clone(&handle);
                    // A client that never sends its request holds only its
                    // own thread, and only up to the limit.
                    std::thread::Builder::new()
                        .name("request".to_owned())
                        .spawn(move || {
                            answer(connection, &*handle);
                            drop(place);
                        })
                        .map(|_| ())
                });
            })
            .map(|_| ())
    }
}

/// One of the [`MOST_CONNECTIONS`], free again when dropped.
struct Place(Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The time left until `deadline`, for the next read or write.
fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

/// Reads one request, gives it to `handle` and sends the answer. A request
/// that makes no sense is dropped, and the connection closed.
fn answer(mut connection: platform::Connection, handle: &dyn Fn(Request)) {
    connection.set_deadline(Instant::now() + PEER_LIMIT);
    let Ok(files) = wire::read_request(&mut connection) else {
        return;
    };
    let (sender, receiver) = mpsc::channel();
    handle(Request {
        files,
        answer: sender,
    });
    // Without an answer the connection closes, and the launch tries again.
    let Ok(result) = receiver.recv() else {
        return;
    };
    connection.set_deadline(Instant::now() + PEER_LIMIT);
    let sent = io::Write::write_all(&mut connection, &wire::answer(&result))
        .and_then(|()| connection.finish());
    if let Err(error) = sent
        && !is_closed(&error)
    {
        eprintln!("pleat: cannot answer a second launch: {error}");
    }
}

/// The files of a later launch, to open in this process.
#[derive(Debug)]
pub struct Request {
    /// Absolute paths; none when the launch named no file.
    pub files: Vec<PathBuf>,
    answer: mpsc::Sender<Result<(), String>>,
}

impl Request {
    /// Tells the launch that the files are open, or why not.
    pub fn answer(self, result: Result<(), String>) {
        // The launch may have given up.
        self.answer.send(result).ok();
    }
}
