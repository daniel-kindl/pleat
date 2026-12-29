use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{FileProblem, Manifest, RELEASE_KEY, Refusal, check, of_archives, of_folder};

/// A folder of one test, gone after it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("pleat-release-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap_or_else(|error| panic!("{error}"));
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // What is left in the temporary folder does not matter to the test.
        let _ = fs::remove_dir_all(&self.0);
    }
}

const RELEASE: &str = "RWQ9Wv+U0BOvkm0uP+2yBf24TRchM8fQnxeyLwHKVjEVcf7cN4obXupQ";
const OTHER: &str = "RWRKptVJB6BumBTnbu//xF+b2+viYzi0QfufrIpMIt/cj/1by0RqMADf";
/// The system of the signed manifests, on each one that the tests run on.
const LINUX: &str = "linux-x64";
const GOOD: &str = include_str!("fixtures/good.toml");
const GOOD_SIGNATURE: &str = include_str!("fixtures/good.minisig");

fn write(folder: &Path, name: &str, content: &str) {
    let file = folder.join(name);
    fs::create_dir_all(file.parent().unwrap_or(folder)).unwrap_or_else(|error| panic!("{error}"));
    fs::write(file, content).unwrap_or_else(|error| panic!("{error}"));
}

/// A folder with the files of `good.toml` and this manifest and signature.
fn installation(manifest: &str, signature: &str) -> Folder {
    let folder = Folder::new();
    let path = folder.path();
    write(path, "LICENSE", "the license\n");
    write(path, "pleat", "the program\n");
    write(path, "plugins/search.wasm", "a plugin\n");
    write(path, "release-manifest.toml", manifest);
    write(path, "release-manifest.toml.minisig", signature);
    folder
}

fn good() -> Folder {
    installation(GOOD, GOOD_SIGNATURE)
}

fn refusal(folder: &Folder) -> Option<Refusal> {
    check(folder.path(), Some(RELEASE), LINUX).err()
}

fn problems(folder: &Folder) -> Vec<(String, FileProblem)> {
    let checked =
        check(folder.path(), Some(RELEASE), LINUX).unwrap_or_else(|error| panic!("{error}"));
    checked.problems
}

#[test]
fn an_authentic_manifest_and_its_files_are_accepted() {
    let folder = good();
    write(folder.path(), "pleat.toml", "changed by the user\n");
    write(folder.path(), "notes.txt", "of the user\n");
    let checked =
        check(folder.path(), Some(RELEASE), LINUX).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(checked.problems, []);
    assert_eq!(checked.files, 3);
    assert_eq!(checked.version, "1.2.3");
    assert_eq!(checked.commit, "0123456789abcdef0123456789abcdef01234567");
    assert_eq!(checked.added_plugins, [""; 0]);
}

#[test]
fn a_plugin_that_the_release_does_not_have_is_named() {
    let folder = good();
    write(folder.path(), "plugins/mine.wasm", "of the user\n");
    let checked =
        check(folder.path(), Some(RELEASE), LINUX).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(checked.problems, []);
    assert_eq!(checked.added_plugins, ["plugins/mine.wasm"]);
}

#[test]
fn a_file_with_another_sha_256_and_a_missing_file_are_named() {
    let folder = good();
    write(folder.path(), "pleat", "another program\n");
    fs::remove_file(folder.path().join("plugins/search.wasm"))
        .unwrap_or_else(|error| panic!("{error}"));
    fs::remove_file(folder.path().join("LICENSE")).unwrap_or_else(|error| panic!("{error}"));
    fs::create_dir(folder.path().join("LICENSE")).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        problems(&folder),
        [
            ("LICENSE".to_owned(), FileProblem::NotAFile),
            ("pleat".to_owned(), FileProblem::Changed),
            ("plugins/search.wasm".to_owned(), FileProblem::Missing),
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_folder_is_refused() {
    use std::os::unix::fs::symlink;

    let folder = good();
    let outside = Folder::new();
    // The same content: only where it is counts.
    write(outside.path(), "search.wasm", "a plugin\n");
    let plugins = folder.path().join("plugins");
    fs::remove_dir_all(&plugins).unwrap_or_else(|error| panic!("{error}"));
    symlink(outside.path(), &plugins).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        problems(&folder),
        [("plugins/search.wasm".to_owned(), FileProblem::Outside)]
    );

    // One that stays inside is as good as the file.
    let folder = good();
    let program = folder.path().join("pleat");
    fs::rename(&program, folder.path().join("real")).unwrap_or_else(|error| panic!("{error}"));
    symlink("real", &program).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(problems(&folder), []);
}

#[test]
fn nothing_is_accepted_without_a_release_key() {
    assert_eq!(
        check(good().path(), None, LINUX).err(),
        Some(Refusal::NoKey)
    );
}

#[test]
fn a_missing_manifest_or_signature_is_refused() {
    for (name, expected) in [
        ("release-manifest.toml", Refusal::NoManifest),
        ("release-manifest.toml.minisig", Refusal::NoSignature),
    ] {
        let folder = good();
        fs::remove_file(folder.path().join(name)).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(refusal(&folder), Some(expected), "{name}");
    }
}

#[test]
fn a_changed_manifest_an_unknown_key_and_a_wrong_signature_are_refused() {
    let changed = GOOD.replace("1.2.3", "1.2.4");
    for (manifest, signature, expected) in [
        (changed.as_str(), GOOD_SIGNATURE, Refusal::Changed),
        (
            GOOD,
            include_str!("fixtures/other.minisig"),
            Refusal::UnknownKey,
        ),
        (GOOD, "no signature", Refusal::MalformedSignature),
        (
            GOOD,
            include_str!("fixtures/legacy.minisig"),
            Refusal::MalformedSignature,
        ),
        // Not TOML at all: the signature is what is said first.
        ("[[", GOOD_SIGNATURE, Refusal::Changed),
    ] {
        let folder = installation(manifest, signature);
        assert_eq!(refusal(&folder), Some(expected), "{manifest} {signature}");
    }
    let folder = good();
    assert_eq!(
        check(folder.path(), Some(OTHER), LINUX).err(),
        Some(Refusal::UnknownKey)
    );
}

#[test]
fn a_signed_manifest_of_another_format_or_with_a_bad_path_is_refused() {
    for (manifest, signature, expected) in [
        (
            include_str!("fixtures/format.toml"),
            include_str!("fixtures/format.minisig"),
            Refusal::UnknownFormat(2),
        ),
        (
            include_str!("fixtures/malformed.toml"),
            include_str!("fixtures/malformed.minisig"),
            Refusal::Malformed,
        ),
        (
            include_str!("fixtures/parent.toml"),
            include_str!("fixtures/parent.minisig"),
            Refusal::BadPath("../outside".to_owned()),
        ),
    ] {
        let folder = installation(manifest, signature);
        assert_eq!(refusal(&folder), Some(expected));
    }
}

/// A file of an installation can be changed while all files of such a manifest are
/// there.
#[test]
fn a_signed_manifest_of_other_files_is_refused() {
    let windows = check(good().path(), Some(RELEASE), "windows-x64");
    assert_eq!(windows.err(), Some(Refusal::OtherFiles));
    let folder = Folder::new();
    write(folder.path(), "a.zip", "abc");
    let archives = of_archives(&[folder.path().join("a.zip")], "1", "c");
    let archives = archives.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(archives.check_system(LINUX), Err(Refusal::OtherFiles));
}

#[test]
fn a_path_that_can_leave_the_folder_is_refused() {
    let digest = "0".repeat(64);
    for path in [
        "",
        "/etc/passwd",
        "../a",
        "a/../b",
        "a/..",
        "./a",
        "a//b",
        "a/",
        "C:/a",
        "C:a",
        "a\\b",
        "\\\\host\\share",
        "a:stream",
        "a\nb",
    ] {
        let text = format!(
            "format = 1\nversion = \"1\"\ncommit = \"c\"\n[[files]]\npath = {}\nsha256 = \"{digest}\"\n",
            toml::Value::String(path.to_owned())
        );
        assert_eq!(
            Manifest::read(text.as_bytes()).err(),
            Some(Refusal::BadPath(path.to_owned())),
            "{path:?}"
        );
    }
}

#[test]
fn a_manifest_that_is_not_as_pleat_writes_it_is_refused() {
    let digest = "0".repeat(64);
    let head = "format = 1\nversion = \"1\"\ncommit = \"c\"\n";
    let entry = format!("[[files]]\npath = \"a\"\nsha256 = \"{digest}\"\n");
    for text in [
        String::new(),
        head.to_owned(),
        format!("version = \"1\"\ncommit = \"c\"\n{entry}"),
        format!("format = 1\ncommit = \"c\"\n{entry}"),
        format!("{head}other = 1\n{entry}"),
        format!("{head}system = 1\n{entry}"),
        format!("{head}{entry}other = 1\n"),
        format!("{head}{entry}{entry}"),
        format!("{head}[[files]]\npath = \"a\"\nsha256 = \"00\"\n"),
        format!("{head}[[files]]\npath = \"a\"\n"),
    ] {
        let read = Manifest::read(text.as_bytes());
        assert_eq!(read.err(), Some(Refusal::Malformed), "{text}");
    }
    assert!(Manifest::read(format!("{head}{entry}").as_bytes()).is_ok());
}

#[test]
fn the_manifest_of_a_folder_has_each_file_but_the_settings_and_itself() {
    let folder = good();
    write(folder.path(), "pleat.toml", "settings\n");
    let manifest = of_folder(
        folder.path(),
        "1.2.3",
        "0123456789abcdef0123456789abcdef01234567",
        "linux-x64",
    )
    .unwrap_or_else(|error| panic!("{error}"));
    // The fixture that minisign signed, so also the same bytes each time.
    assert_eq!(manifest.to_string(), GOOD);
    assert_eq!(
        Manifest::read(manifest.to_string().as_bytes()),
        Ok(manifest)
    );
}

#[test]
fn the_manifest_of_the_release_lists_the_archives() {
    let folder = Folder::new();
    write(folder.path(), "b.zip", "abc");
    write(folder.path(), "a.tar.gz", "abc");
    let archives: [PathBuf; 2] = [folder.path().join("b.zip"), folder.path().join("a.tar.gz")];
    let manifest = of_archives(&archives, "1", "c").unwrap_or_else(|error| panic!("{error}"));
    let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(
        manifest.to_string(),
        format!(
            "format = 1\nversion = \"1\"\ncommit = \"c\"\n\n[[files]]\npath = \"a.tar.gz\"\nsha256 = \"{digest}\"\n\n[[files]]\npath = \"b.zip\"\nsha256 = \"{digest}\"\n"
        )
    );
}

#[test]
fn the_pinned_key_is_the_published_one_and_no_key_of_the_tests() {
    let published = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/trust/release-key.pub");
    let line = fs::read_to_string(published)
        .ok()
        .and_then(|text| text.lines().nth(1).map(str::to_owned));
    assert_eq!(RELEASE_KEY.map(str::to_owned), line);
    for test_key in [RELEASE, OTHER] {
        assert_ne!(RELEASE_KEY, Some(test_key));
    }
    if let Some(key) = RELEASE_KEY {
        assert!(minisign_verify::PublicKey::from_base64(key).is_ok());
    }
}
