//! What the window shows of a document: in its tab and in the document list.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf, absolute};

use gpui::SharedString;

use crate::editor::Editor;

/// What the window shows of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub name: SharedString,
    /// The folder of its file, if it has one.
    pub(super) folder: Option<PathBuf>,
    /// Whether the document has unsaved edits.
    pub edited: bool,
}

impl Label {
    pub(super) fn of(editor: &Editor) -> Self {
        Self {
            name: editor.name().into(),
            folder: editor.path().and_then(Path::parent).map(Path::to_path_buf),
            edited: editor.is_modified() || editor.waits_with_edits(),
        }
    }
}

/// The folder that the window shows with each name: only one with the same
/// name as another gets it, and only the last parts that tell them apart.
pub fn folders(labels: &[&Label]) -> Vec<Option<SharedString>> {
    let folder = |label: &Label| absolute(label.folder.as_ref()?).ok();
    let shown = labels.iter().enumerate().map(|(index, label)| {
        let others = labels.iter().enumerate();
        let others = others.filter(|(other, twin)| *other != index && twin.name == label.name);
        let mut others = others.map(|(_, twin)| folder(twin)).peekable();
        others.peek()?;
        let own = folder(label)?;
        let depth = others
            .flatten()
            .map(|other| depth_apart(&own, &other))
            .max();
        Some(end(&own, depth.unwrap_or(1)).display().to_string().into())
    });
    shown.collect()
}

/// How many of the last parts of `one` tell it apart from `other`.
fn depth_apart(one: &Path, other: &Path) -> usize {
    let parts = |path| Path::components(path).rev().map(Component::as_os_str);
    let same = parts(one).zip(parts(other)).take_while(|(a, b)| a == b);
    same.count() + 1
}

/// The last `count` parts of `path`.
fn end(path: &Path, count: usize) -> PathBuf {
    let parts: Vec<&OsStr> = path.components().map(Component::as_os_str).collect();
    parts[parts.len().saturating_sub(count)..].iter().collect()
}

#[cfg(test)]
mod tests {
    use std::path::{MAIN_SEPARATOR_STR, Path};

    use super::{Label, folders};

    fn label(path: &str) -> Label {
        let path = Path::new(path);
        let name = path.file_name().map(|name| name.to_string_lossy());
        Label {
            name: name.unwrap_or_default().into_owned().into(),
            folder: path.parent().map(Path::to_path_buf),
            edited: false,
        }
    }

    fn shown(paths: &[&str]) -> Vec<String> {
        let labels: Vec<_> = paths.iter().map(|path| label(path)).collect();
        let folders = folders(&labels.iter().collect::<Vec<_>>()).into_iter();
        let folders = folders.map(|folder| folder.map_or_default(|f| f.to_string()));
        folders
            .map(|folder| folder.replace(MAIN_SEPARATOR_STR, "/"))
            .collect()
    }

    #[test]
    fn only_a_name_that_two_documents_have_shows_its_folder() {
        assert_eq!(shown(&["/a/x.txt", "/b/y.txt"]), ["", ""]);
        assert_eq!(shown(&["/a/x.txt", "/b/x.txt", "/b/y.txt"]), ["a", "b", ""]);
    }

    #[test]
    fn a_folder_shows_as_many_parts_as_tell_it_apart() {
        assert_eq!(shown(&["/a/src/x", "/b/src/x"]), ["a/src", "b/src"]);
        assert_eq!(
            shown(&["/a/src/x", "/b/src/x", "/c/x"]),
            ["a/src", "b/src", "c"]
        );
        // One of them is a part of the other.
        assert_eq!(shown(&["/src/x", "/a/src/x"])[1], "a/src");
    }

    #[test]
    fn a_document_without_a_file_has_no_folder() {
        let mut untitled = label("/a/x");
        untitled.folder = None;
        let other = label("/a/x");
        let folders = folders(&[&untitled, &other]);
        assert_eq!(folders, [None, Some("a".into())]);
    }
}
