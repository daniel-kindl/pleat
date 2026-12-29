//! Linux: the signal, and the files that are in memory.

use std::ops::Range;

use crash_context::CrashContext;

use super::{Fault, Kind};

/// How far from the stack pointer the code of a full stack writes: more than a
/// page and a few frames. All memory there that is in use can be read.
const NEAR: u64 = 64 * 1024;

/// What the signal says.
pub fn fault(context: &CrashContext) -> Fault {
    let signal = context.siginfo.ssi_signo;
    let wanted = wanted(&context.siginfo);
    let (instruction, stack) = registers(context);
    let is_near = |(wanted, stack): (u64, u64)| wanted.abs_diff(stack) <= NEAR;
    let kind = match i32::try_from(signal) {
        Ok(libc::SIGSEGV) if wanted.zip(stack).is_some_and(is_near) => {
            Kind::Name(b"SIGSEGV, full stack")
        }
        Ok(libc::SIGSEGV) => Kind::Name(b"SIGSEGV"),
        Ok(libc::SIGABRT) => Kind::Name(b"SIGABRT"),
        Ok(libc::SIGBUS) => Kind::Name(b"SIGBUS"),
        Ok(libc::SIGFPE) => Kind::Name(b"SIGFPE"),
        Ok(libc::SIGILL) => Kind::Name(b"SIGILL"),
        Ok(libc::SIGTRAP) => Kind::Name(b"SIGTRAP"),
        _ => Kind::Number(signal),
    };
    Fault {
        kind,
        instruction,
        wanted,
    }
}

/// The address of a wrong access, if the system knows it.
fn wanted(signal: &libc::signalfd_siginfo) -> Option<u64> {
    /// `SI_KERNEL`: a wrong access without an address. Smaller ones have it, and
    /// those from 0 down come from a process.
    const FROM_KERNEL: i32 = 0x80;
    let is_access = [libc::SIGSEGV, libc::SIGBUS]
        .iter()
        .any(|access| access.cast_unsigned() == signal.ssi_signo);
    // `crash-handler` copies a `siginfo_t` into this other type, so the fields
    // have other names: `si_addr` is where the user and the file are here.
    let address = u64::from(signal.ssi_uid) | u64::from(signal.ssi_fd.cast_unsigned()) << 32;
    (is_access && (1..FROM_KERNEL).contains(&signal.ssi_code)).then_some(address)
}

/// The addresses of the instruction and of the end of the stack.
#[cfg(target_arch = "x86_64")]
fn registers(context: &CrashContext) -> (Option<u64>, Option<u64>) {
    /// `REG_RSP` and `REG_RIP` of the C library.
    const STACK: usize = 15;
    const INSTRUCTION: usize = 16;
    let registers = &context.context.uc_mcontext.gregs;
    (
        Some(registers[INSTRUCTION].cast_unsigned()),
        Some(registers[STACK].cast_unsigned()),
    )
}

/// Pleat is built for no other processor yet.
#[cfg(not(target_arch = "x86_64"))]
fn registers(_context: &CrashContext) -> (Option<u64>, Option<u64>) {
    (None, None)
}

/// Where the file is in memory that has the code at `address`.
pub fn module_at(address: usize) -> Option<Range<u64>> {
    let maps = std::fs::read("/proc/self/maps").ok()?;
    module_in(&String::from_utf8_lossy(&maps), address as u64)
}

/// A line of the list of what is in memory: its place and its file.
fn part(line: &str) -> Option<(Range<u64>, (&str, &str))> {
    let mut words = line.split_ascii_whitespace();
    let (start, end) = words.next()?.split_once('-')?;
    let number = |text| u64::from_str_radix(text, 16).ok();
    // After the rights and the place in the file.
    let file = (words.nth(2)?, words.next()?);
    Some((number(start)?..number(end)?, file))
}

/// The parts of one file that follow each other. The same file can be in memory
/// a second time, to be read.
fn module_in(maps: &str, address: u64) -> Option<Range<u64>> {
    let parts: Vec<_> = maps.lines().filter_map(part).collect();
    let mut modules = parts.chunk_by(|(_, one), (_, next)| one == next);
    let module = modules.find(|parts| parts.iter().any(|(place, _)| place.contains(&address)))?;
    let [(first, (_, file)), ..] = module else {
        return None;
    };
    let (last, _) = module.last()?;
    // Memory without a file has the number 0.
    (*file != "0").then_some(first.start..last.end)
}

#[cfg(test)]
mod tests {
    use super::module_in;

    const MAPS: &str = "\
1000-2000 r--p 00000000 00:2a 77 /opt/a folder/pleat
2000-3000 r-xp 00001000 00:2a 77 /opt/a folder/pleat
3000-4000 rw-p 00000000 00:00 0
5000-6000 r--p 00000000 00:01 8 /memfd:pleat-plugin (deleted)
6000-7000 r-xp 00001000 00:01 8 /memfd:pleat-plugin (deleted)
7000-8000 r-xp 00000000 00:01 9 /memfd:pleat-plugin (deleted)
9000-a000 r--p 00000000 00:2a 77 /opt/a folder/pleat
";

    #[test]
    fn a_module_is_all_parts_of_its_file() {
        assert_eq!(module_in(MAPS, 0x2010), Some(0x1000..0x3000));
        // Two plugins differ only in the number of the file.
        assert_eq!(module_in(MAPS, 0x5000), Some(0x5000..0x7000));
        assert_eq!(module_in(MAPS, 0x7fff), Some(0x7000..0x8000));
    }

    #[test]
    fn memory_without_a_file_is_no_module() {
        for address in [0, 0x3500, 0x4500, 0xa000] {
            assert_eq!(module_in(MAPS, address), None, "{address:#x}");
        }
    }
}
