//! One process per installation (spec R-047, plan increment 8f). Each test
//! has its own installation folder, so its own endpoint.
#![cfg(any(windows, target_os = "linux"))]

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pleat_instance::{Endpoint, Error, Launch, Request, Server};

const LIMIT: Duration = Duration::from_secs(10);

/// A fresh installation folder for one test.
fn installation(name: &str) -> io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "pleat-instance-{}-{nanos}-{name}",
        std::process::id()
    ));
    std::fs::create_dir(&folder)?;
    Ok(folder)
}

fn first(folder: &Path) -> io::Result<Server> {
    match launch(folder, &[], LIMIT)? {
        Ok(Launch::First(server)) => Ok(server),
        other => Err(io::Error::other(format!("not the first launch: {other:?}"))),
    }
}

fn launch(folder: &Path, files: &[PathBuf], limit: Duration) -> io::Result<Result<Launch, Error>> {
    Ok(Endpoint::of(folder)?.launch(files, limit))
}

/// Serves with `answer`, and gives what was forwarded.
fn serve(
    server: Server,
    answer: impl Fn(&[PathBuf]) -> Result<(), String> + Send + Sync + 'static,
) -> io::Result<mpsc::Receiver<Vec<PathBuf>>> {
    let (sender, forwarded) = mpsc::channel();
    server.serve(move |request: Request| {
        let result = answer(&request.files);
        sender.send(request.files.clone()).ok();
        request.answer(result);
    })?;
    Ok(forwarded)
}

#[test]
fn a_second_launch_forwards_its_files_and_ends() -> io::Result<()> {
    let folder = installation("forward")?;
    let forwarded = serve(first(&folder)?, |_| Ok(()))?;
    let files = [folder.join("a file.txt"), folder.join("žluťoučký 🐎.txt")];
    assert!(matches!(
        launch(&folder, &files, LIMIT)?,
        Ok(Launch::Forwarded)
    ));
    assert_eq!(forwarded.recv_timeout(LIMIT).ok(), Some(files.to_vec()));
    // Again, and without a file: the endpoint takes one after another.
    for _ in 0..20 {
        assert!(matches!(
            launch(&folder, &[], LIMIT)?,
            Ok(Launch::Forwarded)
        ));
        assert_eq!(forwarded.recv_timeout(LIMIT).ok(), Some(Vec::new()));
    }
    // Neither launch wrote to the installation: no lock file (R-047).
    assert_eq!(std::fs::read_dir(&folder)?.count(), 0);
    std::fs::remove_dir(folder)
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_name_that_is_not_utf_8_is_forwarded_as_it_is() -> io::Result<()> {
    use std::os::unix::ffi::OsStringExt;
    let folder = installation("bytes")?;
    let forwarded = serve(first(&folder)?, |_| Ok(()))?;
    let file = folder.join(std::ffi::OsString::from_vec(b"\xff\xfe name".to_vec()));
    let files = [file];
    assert!(matches!(
        launch(&folder, &files, LIMIT)?,
        Ok(Launch::Forwarded)
    ));
    assert_eq!(forwarded.recv_timeout(LIMIT).ok(), Some(files.to_vec()));
    std::fs::remove_dir(folder)
}

#[test]
fn launches_at_the_same_time_are_all_forwarded() -> io::Result<()> {
    let folder = installation("crowd")?;
    let forwarded = serve(first(&folder)?, |_| {
        std::thread::sleep(Duration::from_millis(20));
        Ok(())
    })?;
    let launches: Vec<_> = (0..8)
        .map(|number| {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let files = [folder.join(format!("{number}.txt"))];
                matches!(launch(&folder, &files, LIMIT), Ok(Ok(Launch::Forwarded)))
            })
        })
        .collect();
    for launched in launches {
        assert!(launched.join().is_ok_and(|forwarded| forwarded));
    }
    let mut files = Vec::new();
    for _ in 0..8 {
        files.extend(forwarded.recv_timeout(LIMIT).map_err(io::Error::other)?);
    }
    files.sort();
    let expected: Vec<_> = (0..8)
        .map(|number| folder.join(format!("{number}.txt")))
        .collect();
    assert_eq!(files, expected);
    assert!(forwarded.try_recv().is_err());
    std::fs::remove_dir(folder)
}

#[test]
fn a_file_the_running_process_cannot_open_fails_the_second_launch() -> io::Result<()> {
    let folder = installation("refused")?;
    let _forwarded = serve(first(&folder)?, |_| Err("cannot open x: gone".to_owned()))?;
    match launch(&folder, &[folder.join("x")], LIMIT)? {
        Err(error @ Error::Refused(_)) => assert_eq!(error.to_string(), "cannot open x: gone"),
        other => panic!("{other:?}"),
    }
    std::fs::remove_dir(folder)
}

#[test]
fn a_running_process_that_does_not_answer_is_an_error() -> io::Result<()> {
    let folder = installation("hung")?;
    let (sender, held) = mpsc::channel();
    first(&folder)?.serve(move |request| {
        // Kept, never answered.
        sender.send(request).ok();
    })?;
    let start = Instant::now();
    let result = launch(&folder, &[], Duration::from_millis(300))?;
    assert!(matches!(result, Err(Error::NoAnswer)), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(5));
    drop(held);
    std::fs::remove_dir(folder)
}

#[test]
fn separate_installations_are_independent() -> io::Result<()> {
    let (one, two) = (installation("one")?, installation("two")?);
    assert_ne!(Endpoint::of(&one)?.name(), Endpoint::of(&two)?.name());
    let _one = first(&one)?;
    let _two = first(&two)?;
    std::fs::remove_dir(one)?;
    std::fs::remove_dir(two)
}

#[test]
fn the_name_is_the_hash_of_the_canonical_path() -> io::Result<()> {
    let folder = installation("name")?;
    let name = Endpoint::of(&folder)?;
    let other_spelling = folder
        .join("..")
        .join(folder.file_name().unwrap_or_default());
    assert_eq!(Endpoint::of(&other_spelling)?.name(), name.name());
    #[cfg(target_os = "linux")]
    {
        let link = folder.join("link");
        std::os::unix::fs::symlink(&folder, &link)?;
        assert_eq!(Endpoint::of(&link)?.name(), name.name());
        std::fs::remove_file(link)?;
        // printf / | sha256sum. Another name would let an updated Pleat run
        // beside the one it replaced.
        assert_eq!(
            Endpoint::of(Path::new("/"))?.name(),
            "pleat-1-8a5edab282632443219e051e4ade2d1d5bbc671c781051bf1437897cbdfea0f1"
        );
    }
    assert!(Endpoint::of(&folder.join("missing")).is_err());
    std::fs::remove_dir(folder)
}

/// The child of the kill test: holds the endpoint until it is killed.
#[test]
fn hold_child() {
    let Some(folder) = std::env::var_os("PLEAT_HOLD_FOLDER") else {
        return;
    };
    let folder = PathBuf::from(folder);
    if let Ok(server) = first(&folder) {
        let served = server.serve(|request| request.answer(Ok(())));
        if served.is_ok() && std::fs::write(folder.join("held"), "").is_ok() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}

fn holder(folder: &Path) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(["hold_child", "--exact", "--test-threads=1"])
        .env("PLEAT_HOLD_FOLDER", folder)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

#[test]
fn after_a_kill_the_next_launch_becomes_the_running_process() -> io::Result<()> {
    let folder = installation("kill")?;
    let mut child = holder(&folder)?;
    let start = Instant::now();
    while !folder.join("held").exists() && start.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(10));
    }
    let while_held = launch(&folder, &[], LIMIT)?;
    child.kill()?;
    child.wait()?;
    assert!(
        matches!(while_held, Ok(Launch::Forwarded)),
        "{while_held:?}"
    );
    // Killed, not closed: nothing is left to clean up first.
    drop(first(&folder)?);
    std::fs::remove_dir_all(folder)
}

#[cfg(target_os = "linux")]
#[test]
fn a_request_that_makes_no_sense_does_not_end_the_endpoint() -> io::Result<()> {
    use std::io::{Read, Write};
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};
    let folder = installation("garbage")?;
    let forwarded = serve(first(&folder)?, |_| Ok(()))?;
    let address = SocketAddr::from_abstract_name(Endpoint::of(&folder)?.name())?;
    // Too many files, a path longer than any, and nothing at all.
    for bytes in [&[0xff; 4][..], &[1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff], &[]] {
        let mut stream = UnixStream::connect_addr(&address)?;
        stream.write_all(bytes)?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).ok();
        assert_eq!(answer, b"");
    }
    assert!(matches!(
        launch(&folder, &[], LIMIT)?,
        Ok(Launch::Forwarded)
    ));
    assert_eq!(forwarded.recv_timeout(LIMIT).ok(), Some(Vec::new()));
    assert!(forwarded.try_recv().is_err());
    std::fs::remove_dir(folder)
}

/// Connects as a launch does, without its checks.
#[cfg(target_os = "linux")]
fn raw_client(name: &str) -> io::Result<std::os::unix::net::UnixStream> {
    use std::os::linux::net::SocketAddrExt;
    let address = std::os::unix::net::SocketAddr::from_abstract_name(name)?;
    std::os::unix::net::UnixStream::connect_addr(&address)
}

/// Connects as a launch does, without its checks.
#[cfg(windows)]
fn raw_client(name: &str) -> io::Result<std::fs::File> {
    let start = Instant::now();
    loop {
        let opened = std::fs::File::options()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\{name}"));
        match opened {
            // Busy: the next instance comes at once.
            Err(error) if error.raw_os_error() == Some(231) && start.elapsed() < LIMIT => {
                std::thread::sleep(Duration::from_millis(1));
            }
            result => return result,
        }
    }
}

/// Connections that stop after sending `bytes`, and never read or
/// close, must not keep a later launch out.
fn launch_past_stalled_clients(name: &str, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let folder = installation(name)?;
    let _forwarded = serve(first(&folder)?, |_| Ok(()))?;
    let endpoint = Endpoint::of(&folder)?;
    let mut clients = Vec::new();
    for _ in 0..100 {
        let mut client = raw_client(endpoint.name())?;
        // Over the limit the connection is closed at once.
        client.write_all(bytes).ok();
        clients.push(client);
    }
    let result = launch(&folder, &[], LIMIT)?;
    assert!(matches!(result, Ok(Launch::Forwarded)), "{result:?}");
    drop(clients);
    std::fs::remove_dir(folder)
}

#[test]
fn clients_that_never_send_a_request_do_not_keep_a_launch_out() -> io::Result<()> {
    launch_past_stalled_clients("stalled-writers", &[1, 0])
}

#[test]
fn clients_that_never_read_the_answer_do_not_keep_a_launch_out() -> io::Result<()> {
    launch_past_stalled_clients("stalled-readers", &[0; 4])
}
