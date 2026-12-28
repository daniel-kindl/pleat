use super::Target;
use crate::manifest_section::{blob, with_section};
use crate::versions::API;
use crate::{Kind, Manifest, Refusal, Status};

const GOLDEN: &str = include_str!("../../../../../docs/abi/golden/manifest.json");

/// One section: its name, whether it is writable, and its content.
type Section<'a> = (&'a [u8], bool, &'a [u8]);

fn half(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

fn word(value: usize) -> [u8; 4] {
    u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes()
}

fn long(value: usize) -> [u8; 8] {
    (value as u64).to_le_bytes()
}

/// An ELF shared object for x86-64 with nothing but sections; the table of
/// them comes last.
fn elf(sections: &[Section<'_>]) -> Vec<u8> {
    // After the null section and the one with the names.
    let mut names = b"\0.shstrtab\0".to_vec();
    let mut content = Vec::new();
    let mut headers = vec![0; 64];
    let mut header = |name: usize, kind: usize, flags: usize, at: usize, size: usize| {
        headers.extend([word(name), word(kind)].concat());
        headers.extend([long(flags), long(0), long(at), long(size)].concat());
        headers.extend([word(0), word(0)].concat());
        headers.extend([long(1), long(0)].concat());
    };
    for &(name, writable, bytes) in sections {
        let flags = 2 | usize::from(writable);
        header(names.len(), 1, flags, 64 + content.len(), bytes.len());
        names.extend_from_slice(name);
        names.push(0);
        content.extend_from_slice(bytes);
    }
    header(1, 3, 0, 64 + content.len(), names.len());
    content.extend(names);
    let count = u16::try_from(sections.len() + 2).unwrap_or(0);
    let mut file = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
    file.extend([half(3), half(62)].concat());
    file.extend(word(1));
    file.extend([long(0), long(0), long(64 + content.len())].concat());
    file.extend(word(0));
    file.extend(
        [
            half(64),
            half(56),
            half(0),
            half(64),
            half(count),
            half(count - 1),
        ]
        .concat(),
    );
    assert_eq!(file.len(), 64);
    file.extend(content);
    file.extend(headers);
    file
}

/// Where the headers of [`pe`] start.
const PE_HEADER: usize = 64;

/// A PE DLL for x86-64 with nothing but sections.
fn pe(sections: &[Section<'_>]) -> Vec<u8> {
    let mut file = b"MZ".to_vec();
    file.resize(60, 0);
    file.extend(word(PE_HEADER));
    file.extend(b"PE\0\0");
    let count = u16::try_from(sections.len()).unwrap_or(0);
    file.extend([half(0x8664), half(count)].concat());
    file.extend([word(0), word(0), word(0)].concat());
    file.extend([half(240), half(0x2022)].concat());
    let optional = file.len();
    file.extend(half(0x20b));
    file.resize(optional + 108, 0);
    // 16 data directories, all empty.
    file.extend(word(16));
    file.resize(optional + 240, 0);
    let mut content = Vec::new();
    let start = file.len() + 40 * sections.len();
    for &(name, writable, bytes) in sections {
        let mut padded = name.to_vec();
        padded.resize(8, 0);
        file.extend(padded);
        // The file holds more than the section, as linkers pad it.
        file.extend([word(bytes.len()), word(0x1000)].concat());
        file.extend([word(bytes.len() + 8), word(start + content.len())].concat());
        file.extend([word(0), word(0), word(0)].concat());
        let flags = if writable { 0xc000_0040 } else { 0x4000_0040 };
        file.extend(word(flags));
        content.extend_from_slice(bytes);
        content.extend([0; 8]);
    }
    file.extend(content);
    file
}

fn native_blob() -> Vec<u8> {
    blob(&GOLDEN.replace("\"wasm\"", "\"native\""))
}

type Build = fn(&[Section<'_>]) -> Vec<u8>;
const FORMATS: [(Build, &Target); 2] = [(elf, &Target::LINUX), (pe, &Target::WINDOWS)];

fn read(file: &[u8], target: &Target) -> Result<Manifest, Refusal> {
    Manifest::for_host(file, &API, target)
}

/// Why `file` is refused; it must be.
fn refusal(file: &[u8], target: &Target) -> (Status, String) {
    match read(file, target) {
        Ok(manifest) => panic!("{manifest:?}"),
        Err(refusal) => (refusal.status(), refusal.to_string()),
    }
}

fn refused(status: Status, reason: &str) -> (Status, String) {
    (status, reason.to_owned())
}

#[test]
fn the_manifest_of_a_library_reads_back() {
    let blob = native_blob();
    for (build, target) in FORMATS {
        let file = build(&[(b".text", false, b"code"), (b".pleatmd", false, &blob)]);
        let manifest = read(&file, target);
        let read = manifest.map(|manifest| (manifest.id, manifest.kind));
        assert_eq!(read, Ok(("example.upper".to_owned(), Kind::Native)));
        // Linkers may pad the section with zeros, and only with them.
        let padded = [blob.as_slice(), &[0; 5]].concat();
        assert!(read_ok(&build(&[(b".pleatmd", false, &padded)]), target));
        let dirty = [blob.as_slice(), &[0, 1]].concat();
        let file = build(&[(b".pleatmd", false, &dirty)]);
        let reason = "the manifest blob is followed by bytes that are not 0";
        assert_eq!(
            refusal(&file, target),
            refused(Status::InvalidArgument, reason)
        );
    }
}

fn read_ok(file: &[u8], target: &Target) -> bool {
    read(file, target).is_ok()
}

#[test]
fn a_library_needs_one_read_only_manifest_section() {
    let blob = native_blob();
    let blob = blob.as_slice();
    let one: Section<'_> = (b".pleatmd", false, blob);
    for (build, target) in FORMATS {
        for (sections, reason) in [
            (
                vec![(b".pleatm".as_slice(), false, blob)],
                "the library has no manifest section `.pleatmd`",
            ),
            (
                vec![one, one],
                "the library has more than one manifest section `.pleatmd`",
            ),
            (
                vec![(b".pleatmd".as_slice(), true, blob)],
                "the manifest section `.pleatmd` is not read-only data",
            ),
        ] {
            let file = build(&sections);
            assert_eq!(
                refusal(&file, target),
                refused(Status::InvalidArgument, reason)
            );
        }
    }
}

/// AC-012: a wrong format or architecture is refused with its reason.
#[test]
fn a_library_for_another_system_is_refused() {
    let blob = native_blob();
    let sections: [Section<'_>; 1] = [(b".pleatmd", false, &blob)];
    let incompatible = |reason| refused(Status::Incompatible, reason);
    let [elf, pe] = [elf(&sections), pe(&sections)];
    assert_eq!(
        refusal(&elf, &Target::WINDOWS),
        incompatible("the file is a program or library for Linux, which is not this system")
    );
    assert_eq!(
        refusal(&pe, &Target::LINUX),
        incompatible("the file is a program or library for Windows, which is not this system")
    );
    let with = |file: &[u8], at: usize, bytes: &[u8]| {
        let mut file = file.to_vec();
        file[at..at + bytes.len()].copy_from_slice(bytes);
        file
    };
    let processor = "the library is not for a 64-bit x86-64 processor";
    // 32-bit, big-endian, and ARM64.
    for (at, bytes) in [(4, vec![1]), (5, vec![2]), (18, vec![183, 0])] {
        let file = with(&elf, at, &bytes);
        assert_eq!(refusal(&file, &Target::LINUX), incompatible(processor));
    }
    // 32-bit x86, and ARM64.
    for machine in [0x14c, 0xaa64] {
        let file = with(&pe, PE_HEADER + 4, &half(machine));
        assert_eq!(refusal(&file, &Target::WINDOWS), incompatible(processor));
    }
    // An object file, and a program.
    assert_eq!(
        refusal(&with(&elf, 16, &half(1)), &Target::LINUX),
        incompatible("the file is not a shared library")
    );
    assert_eq!(
        refusal(&with(&pe, PE_HEADER + 22, &half(0x22)), &Target::WINDOWS),
        incompatible("the file is not a DLL")
    );
}

#[test]
fn the_manifest_and_the_file_must_be_of_one_kind() {
    let wasm = blob(GOLDEN);
    for (build, target) in FORMATS {
        assert_eq!(
            refusal(&build(&[(b".pleatmd", false, &wasm)]), target),
            refused(
                Status::Incompatible,
                "the manifest is for a WASM plugin, but the file is a library"
            )
        );
        let module = with_section(b"\0asm\x01\0\0\0".to_vec(), &wasm);
        assert!(read_ok(&module, target));
    }
}

/// Damaged libraries are refused or read, and never panic.
#[test]
fn damaged_libraries_do_not_panic() {
    // A short manifest: what the JSON holds is tested on its own.
    let blob = blob("{}");
    for (build, target) in FORMATS {
        let file = build(&[(b".pleatmd", false, &blob)]);
        assert_eq!(refusal(&file, target).0, Status::BadJson);
        for length in 0..file.len() - 8 {
            let (status, _) = refusal(&file[..length], target);
            assert_ne!(status, Status::BadJson, "{length}");
        }
        let mut damaged = file.clone();
        for at in 0..file.len() {
            for value in 0..=u8::MAX {
                damaged[at] = value;
                assert!(read(&damaged, target).is_err());
            }
            damaged[at] = file[at];
        }
    }
}

/// `file` with `flags` in the header of its first section.
fn elf_flagged(flags: u64) -> Vec<u8> {
    let mut file = elf(&[(b".pleatmd", false, &native_blob())]);
    let table = u64::from_le_bytes(file[40..48].try_into().unwrap_or_default());
    // The header after the null one, and its flags after name and type.
    let at = usize::try_from(table).unwrap_or(0) + 64 + 8;
    file[at..at + 8].copy_from_slice(&flags.to_le_bytes());
    file
}

#[test]
fn a_manifest_section_that_runs_or_is_compressed_is_refused() {
    let reason = "the manifest section `.pleatmd` is not read-only data";
    assert!(read_ok(&elf_flagged(2), &Target::LINUX));
    // Executable, and compressed.
    for flags in [2 | 4, 2 | 0x800] {
        assert_eq!(
            refusal(&elf_flagged(flags), &Target::LINUX),
            refused(Status::InvalidArgument, reason)
        );
    }
}

#[test]
fn a_manifest_section_of_a_dll_must_be_initialized_data() {
    let mut file = pe(&[(b".pleatmd", false, &native_blob())]);
    // The flags end the header of the section, which follows the others.
    let at = PE_HEADER + 4 + 20 + 240 + 36;
    file[at..at + 4].copy_from_slice(&0x4000_0000_u32.to_le_bytes());
    let reason = "the manifest section `.pleatmd` is not read-only data";
    assert_eq!(
        refusal(&file, &Target::WINDOWS),
        refused(Status::InvalidArgument, reason)
    );
}
