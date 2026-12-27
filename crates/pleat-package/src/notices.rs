//! The licenses of everything from others that the archive holds (R-043): the
//! crates in the program and in the bundled plugins, and the standard library
//! of Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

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
    add_crates(&mut notices, &metadata(target)?, &["pleat".to_owned()])?;
    add_crates(&mut notices, &metadata(PLUGIN_TARGET)?, plugins)?;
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

fn metadata(target: &str) -> Result<Value, String> {
    let json = output(
        "cargo",
        &[
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            target,
        ],
    )?;
    serde_json::from_slice(&json).map_err(|error| format!("cargo metadata: {error}"))
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Adds the crates that `roots` are built from, without the ones of build
/// scripts and tests.
fn add_crates(notices: &mut Notices, metadata: &Value, roots: &[String]) -> Result<(), String> {
    let packages: BTreeMap<&str, &Value> = list(&metadata["packages"])
        .iter()
        .map(|package| (string(&package["id"]), package))
        .collect();
    let nodes: BTreeMap<&str, &Value> = list(&metadata["resolve"]["nodes"])
        .iter()
        .map(|node| (string(&node["id"]), node))
        .collect();
    let mut waiting = Vec::new();
    for root in roots {
        let id = packages
            .iter()
            .find(|(_, package)| package["name"] == root.as_str() && package["source"].is_null())
            .map(|(id, _)| *id)
            .ok_or_else(|| format!("the workspace has no package {root}"))?;
        waiting.push(id);
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = waiting.pop() {
        if !seen.insert(id) {
            continue;
        }
        let (Some(package), Some(node)) = (packages.get(id), nodes.get(id)) else {
            return Err(format!("cargo metadata does not describe {id}"));
        };
        // Pleat's own code is under the LICENSE of the archive.
        if !package["source"].is_null() {
            add_crate(notices, package)?;
        }
        for dependency in list(&node["deps"]) {
            // The kind of a normal dependency is null.
            if list(&dependency["dep_kinds"])
                .iter()
                .any(|kind| kind["kind"].is_null())
            {
                waiting.push(string(&dependency["pkg"]));
            }
        }
    }
    Ok(())
}

fn add_crate(notices: &mut Notices, package: &Value) -> Result<(), String> {
    let name = string(&package["name"]);
    let license = package["license"].as_str().unwrap_or("see its text");
    let version = string(&package["version"]);
    let owner = format!("{name} {version}");
    let address = package["repository"].as_str().map_or_else(
        || format!("https://crates.io/crates/{name}/{version}"),
        str::to_owned,
    );
    notices
        .packages
        .insert(format!("{owner} ({license}): {address}"));
    let folder = Path::new(string(&package["manifest_path"]))
        .parent()
        .ok_or_else(|| format!("{owner} has no folder"))?;
    let texts = license_files(folder, package["license_file"].as_str())
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    for text in &texts {
        notices.text(&owner, text);
    }
    if texts.is_empty() {
        if let Some((_, text)) = UPSTREAM.iter().find(|(crate_name, _)| *crate_name == name) {
            notices.text(&owner, text);
        } else if may_use_apache(license) {
            notices.text(&owner, APACHE);
        } else {
            return Err(format!(
                "{owner} ({license}) has no license file: add the one of its repository to \
                 crates/pleat-package/licenses"
            ));
        }
    }
    Ok(())
}

/// Whether the text of Apache-2.0 alone is enough for the SPDX expression.
fn may_use_apache(license: &str) -> bool {
    !license.contains("AND")
        && license
            .split(" OR ")
            .flat_map(|part| part.split('/'))
            .any(|part| part.trim() == "Apache-2.0")
}

/// The texts of the files whose names say that they are a license or a notice.
fn license_files(folder: &Path, named: Option<&str>) -> std::io::Result<Vec<String>> {
    let mut files = BTreeSet::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let is_license = [
            "license",
            "licence",
            "copying",
            "copyright",
            "notice",
            "unlicense",
        ]
        .iter()
        .any(|start| name.starts_with(start));
        if is_license && path.is_file() {
            files.insert(path);
        }
    }
    files.extend(named.map(|name| folder.join(name)));
    files
        .iter()
        .map(|path| {
            let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
            // Without the right to make links, Git for Windows writes the
            // target of a link into a file.
            if text.starts_with("../") && text.lines().count() == 1 {
                let target = std::fs::read(folder.join(text.trim()))?;
                return Ok(String::from_utf8_lossy(&target).into_owned());
            }
            Ok(text)
        })
        .collect()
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

    /// The workspace package `tool`, which needs the crate `one`, which needs
    /// `two` to run and `three` to build, in `folder`.
    fn metadata_in(folder: &Path, license: &str) -> Value {
        let package = |name: &str, source: Option<&str>| {
            std::fs::create_dir_all(folder.join(name)).unwrap();
            json!({
                "id": name, "name": name, "version": "1.0.0", "source": source,
                "license": license, "license_file": null, "repository": null,
                "manifest_path": folder.join(name).join("Cargo.toml"),
            })
        };
        let needs =
            |name: &str, kind: Option<&str>| json!({"pkg": name, "dep_kinds": [{"kind": kind}]});
        json!({
            "packages": [
                package("tool", None),
                package("one", Some("registry")),
                package("two", Some("registry")),
                package("three", Some("registry")),
            ],
            "resolve": {"nodes": [
                {"id": "tool", "deps": [needs("one", None)]},
                {"id": "one", "deps": [needs("two", None), needs("three", Some("build"))]},
                {"id": "two", "deps": []},
                {"id": "three", "deps": []},
            ]},
        })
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
        add_crates(&mut notices, &metadata, &["tool".into()]).unwrap();
        let text = notices.finish();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(text.matches("The terms").count(), 1, "{text}");
        assert!(text.contains("For: one 1.0.0, two 1.0.0\n\nCopyright A\nThe terms\n"));
        assert!(text.contains("For: two 1.0.0\n\nA notice\n"));
        assert!(text.contains("one 1.0.0 (MIT): https://crates.io/crates/one/1.0.0\n"));
        for absent in ["tool", "three", "No license"] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
    }

    #[test]
    fn a_crate_without_a_license_file_stops_the_archive_unless_apache_is_enough() {
        let folder = folder("missing");
        let error = add_crates(
            &mut Notices::default(),
            &metadata_in(&folder, "MIT"),
            &["tool".into()],
        )
        .unwrap_err();
        assert!(
            error.starts_with("one 1.0.0 (MIT) has no license file"),
            "{error}"
        );
        let mut notices = Notices::default();
        add_crates(
            &mut notices,
            &metadata_in(&folder, "MIT OR Apache-2.0"),
            &["tool".into()],
        )
        .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(notices.finish().contains("Apache License"));
        assert!(may_use_apache("MIT/Apache-2.0"));
        assert!(!may_use_apache("Apache-2.0 AND BSD-3-Clause"));
        assert!(!may_use_apache("Apache-2.0 WITH LLVM-exception"));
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
