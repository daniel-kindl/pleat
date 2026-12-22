//! Finds the manifest section `.pleatmd` in a native library, which the
//! system never sees here (`docs/abi/v1.md`, section 12): an ELF shared
//! object or a PE DLL.

use object::read::elf::{FileHeader, SectionHeader};
use object::read::pe::ImageNtHeaders;
use object::{LittleEndian as LE, elf, pe};
use pleat_plugin_api::Refusal;

use super::{incompatible, invalid};

/// The section that holds the manifest blob.
const SECTION: &[u8] = b".pleatmd";

/// The formats of native libraries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    /// Linux.
    Elf,
    /// Windows.
    Pe,
}

/// What a native library must be to run here.
#[derive(Debug)]
pub struct Target {
    /// `None` on a system without native plugins.
    format: Option<Format>,
    /// The processor's names: for people, in ELF and in PE.
    processor: (&'static str, u16, u16),
}

const X86_64: (&str, u16, u16) = ("x86-64", elf::EM_X86_64.0, pe::IMAGE_FILE_MACHINE_AMD64.0);
const ARM64: (&str, u16, u16) = ("ARM64", elf::EM_AARCH64.0, pe::IMAGE_FILE_MACHINE_ARM64.0);

impl Target {
    /// The system that Pleat runs on.
    pub const HOST: Self = Self {
        format: if cfg!(target_os = "linux") {
            Some(Format::Elf)
        } else if cfg!(windows) {
            Some(Format::Pe)
        } else {
            None
        },
        processor: if cfg!(target_arch = "aarch64") {
            ARM64
        } else {
            X86_64
        },
    };
    #[cfg(test)]
    pub const LINUX: Self = Self {
        format: Some(Format::Elf),
        processor: X86_64,
    };
    #[cfg(test)]
    pub const WINDOWS: Self = Self {
        format: Some(Format::Pe),
        processor: X86_64,
    };
}

/// The manifest section of the library `file`; `None` if the file is no ELF
/// and no PE file.
pub fn section<'a>(file: &'a [u8], target: &Target) -> Option<Result<&'a [u8], Refusal>> {
    let (format, system) = if file.starts_with(b"\x7fELF") {
        (Format::Elf, "Linux")
    } else if file.starts_with(b"MZ") {
        (Format::Pe, "Windows")
    } else {
        return None;
    };
    let (processor, for_elf, for_pe) = target.processor;
    let found = if target.format != Some(format) {
        Err(incompatible(&format!(
            "the file is a program or library for {system}, which is not this system"
        )))
    } else if format == Format::Elf {
        in_elf(file, processor, for_elf)
    } else {
        in_pe(file, processor, for_pe)
    };
    Some(found)
}

fn other_processor(processor: &str) -> Refusal {
    incompatible(&format!(
        "the library is not for a 64-bit {processor} processor"
    ))
}

fn malformed(error: object::Error) -> Refusal {
    invalid(&format!("the library is malformed: {error}"))
}

/// The content of the one section among `sections`: whether each is
/// read-only data, and its content.
fn only<'a>(
    mut sections: impl Iterator<Item = (bool, object::Result<&'a [u8]>)>,
) -> Result<&'a [u8], Refusal> {
    let (read_only, content) = sections
        .next()
        .ok_or_else(|| invalid("the library has no manifest section `.pleatmd`"))?;
    if sections.next().is_some() {
        return Err(invalid(
            "the library has more than one manifest section `.pleatmd`",
        ));
    }
    if !read_only {
        return Err(invalid(
            "the manifest section `.pleatmd` is not read-only data",
        ));
    }
    content.map_err(malformed)
}

fn in_elf<'a>(file: &'a [u8], processor: &str, machine: u16) -> Result<&'a [u8], Refusal> {
    // Where these fields are does not depend on the kind of ELF file; the
    // reader takes only a 64-bit one.
    let kind = (file.get(4), file.get(5), half(file, 18));
    if kind != (Some(&2), Some(&1), Some(machine)) {
        return Err(other_processor(processor));
    }
    let header = elf::FileHeader64::<LE>::parse(file).map_err(malformed)?;
    if header.e_type(LE) != elf::ET_DYN {
        return Err(incompatible("the file is not a shared library"));
    }
    let table = header.sections(LE, file).map_err(malformed)?;
    let named = table.iter().filter(|section| {
        let name = table.section_name(LE, section);
        name.is_ok_and(|name| name == SECTION)
    });
    only(named.map(|section| {
        let flags = section.sh_flags(LE).0;
        let data = section.sh_type(LE) == elf::SHT_PROGBITS;
        let other = elf::SHF_WRITE.0 | elf::SHF_EXECINSTR.0 | elf::SHF_COMPRESSED.0;
        (data && flags & other == 0, section.data(LE, file))
    }))
}

fn in_pe<'a>(file: &'a [u8], processor: &str, machine: u16) -> Result<&'a [u8], Refusal> {
    let header = pe::ImageDosHeader::parse(file).map_err(malformed)?;
    let mut offset = u64::from(header.nt_headers_offset());
    // The machine comes after the signature, in 32-bit files too.
    let at = usize::try_from(offset).unwrap_or(usize::MAX);
    if at.checked_add(4).and_then(|at| half(file, at)) != Some(machine) {
        return Err(other_processor(processor));
    }
    let (header, _) = pe::ImageNtHeaders64::parse(file, &mut offset).map_err(malformed)?;
    let flags = header.file_header().characteristics.get(LE).0;
    if flags & pe::IMAGE_FILE_DLL.0 == 0 {
        return Err(incompatible("the file is not a DLL"));
    }
    let table = header.sections(file, offset).map_err(malformed)?;
    let named = table.iter().filter(|section| section.raw_name() == SECTION);
    only(named.map(|section| {
        let flags = section.characteristics.get(LE).0;
        let data = flags & pe::IMAGE_SCN_CNT_INITIALIZED_DATA.0 != 0;
        let other = pe::IMAGE_SCN_MEM_WRITE.0 | pe::IMAGE_SCN_MEM_EXECUTE.0;
        // The virtual size, or less if the file holds less: what is missing
        // would be zeros, and no manifest ends in them.
        (data && flags & other == 0, section.pe_data(file))
    }))
}

/// The little-endian 16-bit number at `at`.
fn half(file: &[u8], at: usize) -> Option<u16> {
    let bytes = file.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

#[cfg(test)]
mod tests;
