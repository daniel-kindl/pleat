//! The licenses of everything from others that the archive holds (R-043): the
//! crates in the program and in the bundled plugins, and the standard library
//! of Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The one of Pleat. Its appendix names the owner of Pleat, so it is not for
/// others: see [`apache_terms`].
const APACHE: &str = include_str!("../../../LICENSE");
/// The licenses of crates that have none in their package and are not under
/// Apache-2.0 either, as their repositories have them.
const UPSTREAM: [(&str, &str); 5] = [
    ("harfrust", include_str!("../licenses/harfrust.txt")),
    ("seahash", include_str!("../licenses/seahash.txt")),
    ("taffy", include_str!("../licenses/taffy.txt")),
    ("zed-xim-ctext", include_str!("../licenses/zed-xim.txt")),
    ("zed-xim-parser", include_str!("../licenses/zed-xim.txt")),
];
/// The crates in the standard library that the page of the toolchain leaves out.
/// Each may be used under Apache-2.0.
const NOT_ON_THE_PAGE: [&str; 4] = ["addr2line", "adler2", "miniz_oxide", "object"];
const PLUGIN_TARGET: &str = "wasm32-unknown-unknown";

/// The texts, each one once, with the names of what it is for.
#[derive(Default)]
struct Notices {
    /// A line for each package.
    packages: BTreeSet<String>,
    /// By the text without its white space, which differs between copies.
    texts: BTreeMap<String, (String, BTreeSet<String>)>,
}

impl Notices {
    fn text(&mut self, owner: &str, text: &str) {
        let key: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (_, owners) = self
            .texts
            .entry(key)
            .or_insert_with(|| (text.trim_matches(['\n', '\r']).to_owned(), BTreeSet::new()));
        owners.insert(owner.to_owned());
    }

    fn finish(self) -> String {
        let mut text = String::from(
            "Pleat contains software of others. This file lists it, and then the text of\n\
             each license with the software that it is for. The source code of a package of\n\
             Rust is at its address.\n\nPACKAGES\n\n",
        );
        for package in &self.packages {
            text.push_str(package);
            text.push('\n');
        }
        text.push_str("\nLICENSES\n");
        // The ones of most packages first.
        let mut texts: Vec<_> = self.texts.into_values().collect();
        texts.sort_by(|(one, owners), (other, others)| {
            others.len().cmp(&owners.len()).then_with(|| one.cmp(other))
        });
        for (license, owners) in texts {
            let owners: Vec<_> = owners.into_iter().collect();
            // Writing to a string does not fail.
            let _ = write!(
                text,
                "\n{}\nFor: {}\n\n{}\n",
                "=".repeat(78),
                owners.join(", "),
                license.replace("\r\n", "\n")
            );
        }
        text
    }
}

/// The text of the notices for the program on `target` and the `plugins`,
/// which are names of packages of this workspace.
pub fn of(target: &str, plugins: &[String]) -> Result<String, String> {
    let mut notices = Notices::default();
    let metadata = metadata()?;
    let program = tree(target, &["pleat".to_owned()])?;
    add_crates(&mut notices, &metadata, &program)?;
    add_crates(&mut notices, &metadata, &tree(PLUGIN_TARGET, plugins)?)?;
    add_standard_library(&mut notices)?;
    Ok(notices.finish())
}

fn output(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// Every crate of the lock file. Which of them a package is built from, only
/// [`tree`] says: the graph in here has crates of features that are off.
fn metadata() -> Result<Value, String> {
    let json = output("cargo", &["metadata", "--locked", "--format-version", "1"])?;
    serde_json::from_slice(&json).map_err(|error| format!("cargo metadata: {error}"))
}

/// The crates that `packages` of the workspace are built from for `target`, one
/// on a line, without the ones of build scripts and tests.
fn tree(target: &str, packages: &[String]) -> Result<String, String> {
    let mut args = vec![
        "tree", "--locked", "--edges", "normal", "--prefix", "none", "--format", "{p}", "--target",
        target,
    ];
    for package in packages {
        args.extend(["--package", package]);
    }
    let lines = output("cargo", &args)?;
    Ok(String::from_utf8_lossy(&lines).into_owned())
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Adds the crates of the lines of a [`tree`].
fn add_crates(notices: &mut Notices, metadata: &Value, tree: &str) -> Result<(), String> {
    // As `name v1.0.0 (source)`.
    let wanted: BTreeSet<(&str, &str)> = tree
        .lines()
        .filter_map(|line| line.split_once(" v"))
        .map(|(name, rest)| (name, rest.split(' ').next().unwrap_or_default()))
        .collect();
    if wanted.is_empty() {
        return Err("cargo tree names no crate".into());
    }
    for (name, version) in wanted {
        let mut found = list(&metadata["packages"])
            .iter()
            .filter(|package| package["name"] == name && package["version"] == version)
            .peekable();
        if found.peek().is_none() {
            return Err(format!("cargo metadata does not describe {name} {version}"));
        }
        // Pleat's own code is under the LICENSE of the archive.
        for package in found.filter(|package| !package["source"].is_null()) {
            add_crate(notices, package)?;
        }
    }
    Ok(())
}

fn add_crate(notices: &mut Notices, package: &Value) -> Result<(), String> {
    let name = string(&package["name"]);
    let license = package["license"].as_str().unwrap_or("see its text");
    let version = string(&package["version"]);
    let owner = format!("{name} {version}");
    let address = address(string(&package["source"]))
        .unwrap_or_else(|| format!("https://crates.io/crates/{name}/{version}"));
    notices
        .packages
        .insert(format!("{owner} ({license}): {address}"));
    let folder = Path::new(string(&package["manifest_path"]))
        .parent()
        .ok_or_else(|| format!("{owner} has no folder"))?;
    let found = license_files(folder, package["license_file"].as_str())
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    for text in &found.texts {
        notices.text(&owner, text);
    }
    if !found.has_own {
        if let Some((_, text)) = UPSTREAM.iter().find(|(crate_name, _)| *crate_name == name) {
            notices.text(&owner, text);
        } else if may_use_apache(license) {
            notices.text(&owner, apache_terms());
        } else {
            return Err(format!(
                "{owner} ({license}) has no license file: add the one of its repository to \
                 crates/pleat-package/licenses"
            ));
        }
    }
    Ok(())
}

/// The page of a commit in Git. `source` is as in
/// `git+https://host/path?rev=commit#commit`.
fn address(source: &str) -> Option<String> {
    let (repository, commit) = source.strip_prefix("git+")?.split_once('#')?;
    let repository = repository.split('?').next()?;
    Some(format!("{repository} at {commit}"))
}

/// The terms of Apache-2.0 without the appendix, which each owner fills in.
fn apache_terms() -> &'static str {
    APACHE.split("   APPENDIX:").next().unwrap_or(APACHE)
}

/// Whether the text of Apache-2.0 alone is enough for the SPDX expression.
fn may_use_apache(license: &str) -> bool {
    !license.contains("AND")
        && license
            .split(" OR ")
            .flat_map(|part| part.split('/'))
            .any(|part| part.trim() == "Apache-2.0")
}

#[derive(Default)]
struct Found {
    texts: Vec<String>,
    /// Whether one is a license of the crate, and not only a notice or the
    /// license of something in it.
    has_own: bool,
}

/// The texts of the files in a crate whose names say that they are a license or
/// a notice. A folder can have the ones of code that the crate has from others.
fn license_files(folder: &Path, named: Option<&str>) -> std::io::Result<Found> {
    let mut files = BTreeSet::new();
    find_license_files(folder, false, &mut files)?;
    let named = named.map(|name| folder.join(name));
    files.extend(named.clone());
    let mut found = Found::default();
    for path in files {
        let mut text = String::from_utf8_lossy(&std::fs::read(&path)?).into_owned();
        // Without the right to make links, Git for Windows writes the target of
        // a link into a file.
        let target = path.parent().unwrap_or(folder).join(text.trim());
        if text.lines().count() == 1 && target.is_file() {
            text = String::from_utf8_lossy(&std::fs::read(target)?).into_owned();
        }
        if text.trim().is_empty() {
            continue;
        }
        let place = path.parent();
        let is_of_crate = place == Some(folder)
            || place.is_some_and(|place| {
                is_folder_of_licenses(place) && place.parent() == Some(folder)
            });
        let is_notice = ["copyright", "notice"]
            .iter()
            .any(|start| lower_name(&path).starts_with(start));
        found.has_own |= is_of_crate && !is_notice || Some(&path) == named.as_ref();
        found.texts.push(text);
    }
    Ok(found)
}

fn lower_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().to_lowercase()
}

/// As REUSE has it: the files in it have the names of the licenses.
fn is_folder_of_licenses(path: &Path) -> bool {
    lower_name(path) == "licenses"
}

fn find_license_files(
    folder: &Path,
    all: bool,
    files: &mut BTreeSet<PathBuf>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = lower_name(&path);
        // A link to a folder leads out of the crate.
        if path.is_dir() && !path.is_symlink() {
            // Not what is not compiled, and not another crate of the repository.
            let is_left_out = ["tests", "examples", "benches", "target", ".git"]
                .contains(&name.as_str())
                || path.join("Cargo.toml").exists();
            if !is_left_out {
                find_license_files(&path, is_folder_of_licenses(&path), files)?;
            }
            continue;
        }
        let is_named = ["license", "licence"]
            .iter()
            .any(|word| name.contains(word))
            || ["copying", "copyright", "notice"]
                .iter()
                .any(|start| name.starts_with(start));
        let is_code = path.extension().is_some_and(|extension| {
            ["rs", "c", "h", "py", "toml"]
                .iter()
                .any(|code| extension.eq_ignore_ascii_case(code))
        });
        if (is_named && !is_code || all) && path.is_file() {
            files.insert(path);
        }
    }
    Ok(())
}

/// Adds the notices that come with the toolchain for its standard library.
fn add_standard_library(notices: &mut Notices) -> Result<(), String> {
    let root = output("rustc", &["--print", "sysroot"])?;
    let documents = Path::new(String::from_utf8_lossy(&root).trim()).join("share/doc/rust");
    let read = |file: &str| {
        let path = documents.join(file);
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let library = read("COPYRIGHT-library.html")?;
    let before = notices.packages.len();
    add_library_page(notices, &library)?;
    if notices.packages.len() < before + 10 {
        return Err("COPYRIGHT-library.html of the toolchain has another form".into());
    }
    for name in NOT_ON_THE_PAGE {
        let owner = format!("{name} (in {LIBRARY})");
        notices.packages.insert(format!(
            "{owner} (Apache-2.0): https://crates.io/crates/{name}"
        ));
        notices.text(&owner, apache_terms());
    }
    // What the page names for the files of Rust itself.
    for license in [
        "Apache-2.0",
        "BSD-2-Clause",
        "LLVM-exception",
        "MIT",
        "Unicode-3.0",
    ] {
        notices.text(LIBRARY, &read(&format!("licenses/{license}.txt"))?);
    }
    Ok(())
}

const LIBRARY: &str = "the Rust standard library";

/// Reads the page with the notices of the standard library: first its own
/// files, then a heading and texts for each package in it.
fn add_library_page(notices: &mut Notices, page: &str) -> Result<(), String> {
    let mut parts = page.split("<h3>");
    let own = parts.next().unwrap_or_default();
    let own = own
        .split_once("<body>")
        .ok_or("COPYRIGHT-library.html has no body")?
        .1;
    notices.packages.insert(format!(
        "{LIBRARY} (Apache-2.0 OR MIT): https://www.rust-lang.org"
    ));
    notices.text(LIBRARY, &without_tags(own));
    for part in parts {
        let (heading, rest) = part
            .split_once("</h3>")
            .ok_or("a heading of COPYRIGHT-library.html has no end")?;
        let name = without_tags(heading);
        let name = name.trim_start_matches(|character: char| !character.is_ascii_alphanumeric());
        let owner = format!("{} (in {LIBRARY})", name.trim());
        let license = rest
            .split_once("<b>License:</b>")
            .and_then(|(_, after)| after.split_once("</p>"))
            .map(|(license, _)| without_tags(license))
            .ok_or_else(|| format!("{owner} has no license"))?;
        notices
            .packages
            .insert(format!("{owner} ({}): https://crates.io", license.trim()));
        for text in rest.split("<pre>").skip(1) {
            let (text, _) = text
                .split_once("</pre>")
                .ok_or_else(|| format!("a text of {owner} has no end"))?;
            notices.text(&owner, &unescaped(text));
        }
    }
    Ok(())
}

/// The text of a piece of HTML, without empty lines.
fn without_tags(html: &str) -> String {
    let mut text = String::new();
    for (index, part) in html.split('<').enumerate() {
        text.push_str(if index == 0 {
            part
        } else {
            part.split_once('>').map_or("", |(_, after)| after)
        });
    }
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    unescaped(&lines.join("\n"))
}

fn unescaped(html: &str) -> String {
    let mut text = html.to_owned();
    // The ampersand last, so that nothing is read twice.
    for (escape, character) in [
        ("&#60;", "<"),
        ("&#62;", ">"),
        ("&#34;", "\""),
        ("&#39;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#38;", "&"),
        ("&amp;", "&"),
    ] {
        text = text.replace(escape, character);
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use serde_json::json;

    use super::*;

    /// Of [`metadata_in`]: `three` is not in it.
    const TREE: &str =
        "tool v1.0.0 (/pleat/tool)\none v1.0.0\ntwo v1.0.0 (proc-macro)\none v1.0.0 (*)\n";

    /// The workspace package `tool` and the crates `one`, `two` and `three` in
    /// `folder`.
    fn metadata_in(folder: &Path, license: &str) -> Value {
        let package = |name: &str, source: Option<&str>| {
            std::fs::create_dir_all(folder.join(name)).unwrap();
            json!({
                "name": name, "version": "1.0.0", "source": source,
                "license": license, "license_file": null,
                "manifest_path": folder.join(name).join("Cargo.toml"),
            })
        };
        json!({"packages": [
            package("tool", None),
            package("one", Some("registry+https://github.com/rust-lang/crates.io-index")),
            package("two", Some("git+https://host/two?rev=abc#abcdef")),
            package("three", Some("registry+https://github.com/rust-lang/crates.io-index")),
        ]})
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("pleat-notices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn each_shipped_crate_has_its_license_and_a_text_is_there_once() {
        let folder = folder("shipped");
        let metadata = metadata_in(&folder, "MIT");
        std::fs::write(folder.join("one/LICENSE-MIT"), "Copyright A\nThe terms").unwrap();
        // The same text with other line ends, through a link that Git for
        // Windows has written as a file.
        std::fs::write(folder.join("LICENSE"), "Copyright A\r\nThe terms\r\n").unwrap();
        std::fs::write(folder.join("two/license"), "../LICENSE").unwrap();
        std::fs::write(folder.join("two/NOTICE.md"), "A notice").unwrap();
        std::fs::write(folder.join("two/readme.md"), "No license").unwrap();
        let mut notices = Notices::default();
        add_crates(&mut notices, &metadata, TREE).unwrap();
        let text = notices.finish();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(text.matches("The terms").count(), 1, "{text}");
        assert!(text.contains("For: one 1.0.0, two 1.0.0\n\nCopyright A\nThe terms\n"));
        assert!(text.contains("For: two 1.0.0\n\nA notice\n"));
        assert!(text.contains("one 1.0.0 (MIT): https://crates.io/crates/one/1.0.0\n"));
        assert!(text.contains("two 1.0.0 (MIT): https://host/two at abcdef\n"));
        for absent in ["tool", "three", "No license"] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
    }

    #[test]
    fn a_crate_without_a_license_file_stops_the_archive_unless_apache_is_enough() {
        let folder = folder("missing");
        let error =
            add_crates(&mut Notices::default(), &metadata_in(&folder, "MIT"), TREE).unwrap_err();
        assert!(
            error.starts_with("one 1.0.0 (MIT) has no license file"),
            "{error}"
        );
        let mut notices = Notices::default();
        add_crates(
            &mut notices,
            &metadata_in(&folder, "MIT OR Apache-2.0"),
            TREE,
        )
        .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let text = notices.finish();
        assert!(text.contains("END OF TERMS AND CONDITIONS"), "{text}");
        // The crates are not of the owner of Pleat.
        assert!(!text.contains("Copyright 20"), "{text}");
        assert!(may_use_apache("MIT/Apache-2.0"));
        assert!(!may_use_apache("Apache-2.0 AND BSD-3-Clause"));
        assert!(!may_use_apache("Apache-2.0 WITH LLVM-exception"));
    }

    #[test]
    fn licenses_in_folders_are_found_and_do_not_stand_for_the_one_of_the_crate() {
        let folder = folder("folders");
        let write = |file: &str, text: &str| {
            let file = folder.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let found = || {
            let mut found = license_files(&folder, None).unwrap();
            found.texts.sort();
            (found.texts.join(" "), found.has_own)
        };
        write("src/tables/LICENSE-UNICODE", "unicode");
        write("protocols/COPYING.LIB", "protocols");
        write("NOTICE", "notice");
        write("LICENSE", "\n");
        for left_out in ["src/license.rs", "tests/LICENSE", "other/LICENSE"] {
            write(left_out, "left out");
        }
        write("other/Cargo.toml", "");
        assert_eq!(found(), ("notice protocols unicode".to_owned(), false));
        write("LICENSES/MIT.txt", "mit");
        assert_eq!(found(), ("mit notice protocols unicode".to_owned(), true));
        // A link to a file beside it, as Git for Windows writes one.
        write("LICENSE", "NOTICE");
        assert_eq!(found().0, "mit notice notice protocols unicode");
        std::fs::remove_file(folder.join("LICENSES/MIT.txt")).unwrap();
        write("legal/terms.txt", "terms");
        let named = license_files(&folder, Some("legal/terms.txt")).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(named.has_own && named.texts.contains(&"terms".to_owned()));
    }

    /// AC-043.
    #[test]
    fn each_direct_dependency_has_a_rationale() {
        let rationales = include_str!("../../../docs/dependencies.md");
        let metadata = metadata().unwrap();
        let own = list(&metadata["packages"])
            .iter()
            .filter(|package| package["source"].is_null());
        let mut count = 0;
        for package in own {
            for dependency in list(&package["dependencies"]) {
                let name = string(&dependency["name"]);
                // One without a source is of this workspace.
                if !dependency["source"].is_null() {
                    count += 1;
                    assert!(
                        rationales.contains(&format!("\n| {name} |")),
                        "docs/dependencies.md has no row for {name}"
                    );
                }
            }
        }
        assert!(count > 0);
    }

    #[test]
    fn a_crate_that_cargo_does_not_describe_stops_the_archive() {
        let folder = folder("unknown");
        let metadata = metadata_in(&folder, "Apache-2.0");
        std::fs::remove_dir_all(&folder).unwrap();
        for tree in ["", "four v1.0.0\n", "one v2.0.0\n"] {
            assert!(add_crates(&mut Notices::default(), &metadata, tree).is_err());
        }
    }

    #[test]
    fn the_page_of_the_standard_library_becomes_text() {
        let page = "<html><body>\n<h2>In-tree files</h2>\n\n<p>Some &#60;files&#62;</p>\n\
            <h3>\u{1f4e6} gimli-1.0.0</h3>\n<p><b>License:</b> MIT</p>\n<pre>\nA &#34;name&#34;\n</pre>\n";
        let mut notices = Notices::default();
        add_library_page(&mut notices, page).unwrap();
        let text = notices.finish();
        assert!(text.contains("In-tree files\nSome <files>\n"), "{text}");
        assert!(
            text.contains("gimli-1.0.0 (in the Rust standard library) (MIT)"),
            "{text}"
        );
        assert!(text.contains("\n\nA \"name\"\n"), "{text}");
    }
}
