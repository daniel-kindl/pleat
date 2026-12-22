//! Holds the endpoint of an installation folder and prints what is
//! forwarded, for `scripts/other-user-check.sh` (AC-047): a running Pleat
//! without a display. Usage: `hold <folder>`.

use std::io::{self, Write};
use std::time::Duration;

use pleat_instance::{Endpoint, Launch};

fn main() -> io::Result<()> {
    let folder = std::env::args_os()
        .nth(1)
        .ok_or_else(|| io::Error::other("usage: hold <folder>"))?;
    let endpoint = Endpoint::of(folder.as_ref())?;
    let launched = endpoint
        .launch(&[], Duration::from_secs(5))
        .map_err(|error| io::Error::other(error.to_string()))?;
    let Launch::First(server) = launched else {
        return Err(io::Error::other("another process holds the endpoint"));
    };
    server.serve(|request| {
        writeln!(io::stdout(), "forwarded {:?}", request.files).ok();
        request.answer(Ok(()));
    })?;
    writeln!(io::stdout(), "holding {}", endpoint.name())?;
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
