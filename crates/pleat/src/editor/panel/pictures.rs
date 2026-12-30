//! The images of a panel (plan increment 11c3, spec R-017). A thread reads
//! them, and a second process decodes each one, so neither the window nor the
//! text waits for them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Context, Global, RenderImage, SharedString, Task};
use pleat_images::{Picture, Space, load};
use pleat_plugins::{ImageFolder, Node, NodeKind};
use pleat_workers::Workers;

use super::{Panel, one_line};
use crate::strings;

/// The most different images that a panel shows.
const MOST_PICTURES: usize = 64;

/// The most bytes that their pixels have together.
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// One image at a time is loaded, whatever the number of windows: a decoder
/// takes a lot of memory. This is a pool of its own, as its thread only waits
/// for the decoder. A panel asks for its next image once it has the one
/// before, so the panels take turns.
struct Decoder(Workers);

impl Global for Decoder {}

impl Default for Decoder {
    fn default() -> Self {
        Self(Workers::new(1))
    }
}

/// The folder that the path of an image begins at, and the path.
pub type Name = (ImageFolder, String);

/// Where the images of a tree are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    pub plugin: Option<PathBuf>,
    /// None for a document without a file.
    pub document: Option<PathBuf>,
}

/// What the panel shows in the place of an image.
#[derive(Clone)]
pub enum Shown {
    /// The image, and its size in logical pixels.
    Picture(Arc<RenderImage>, f32, f32),
    /// That it is not there yet, or why it is not.
    Text(SharedString),
}

impl Shown {
    /// How many bytes its pixels have.
    fn bytes(&self) -> usize {
        match self {
            Self::Picture(image, ..) => image.as_bytes(0).map_or(0, <[u8]>::len),
            Self::Text(_) => 0,
        }
    }
}

/// The images of the tree that a panel shows.
#[derive(Default)]
pub struct Pictures {
    shown: HashMap<Name, Shown>,
    /// Takes them one after the other, and stops once this is gone.
    #[expect(dead_code, reason = "to drop it ends the loading")]
    loading: Option<Task<()>>,
}

impl Pictures {
    /// What to show for the image node.
    pub fn get(&self, folder: ImageFolder, path: &str) -> Option<&Shown> {
        self.shown.get(&(folder, path.to_owned()))
    }

    /// Begins to load the images of `nodes`, in the order they have there.
    /// The ones of the tree before stay until they are loaded anew, so a view
    /// does not flicker with each edit. The rest of them go. Those that `keeps`
    /// names are not loaded anew if they are there.
    pub fn follow<'a>(
        &mut self,
        nodes: impl IntoIterator<Item = &'a Node>,
        folders: &Folders,
        space: Space,
        keeps: impl Fn(&Name) -> bool,
        cx: &mut Context<Panel>,
    ) {
        let (mut shown, mut wanted) = begin(nodes, folders);
        wanted.retain(|(name, _)| {
            let is_there = matches!(self.shown.get(name), Some(Shown::Picture(..)));
            if is_there {
                shown.extend(self.shown.remove_entry(name));
            }
            !(is_there && keeps(name))
        });
        self.release(cx);
        let loading = (!wanted.is_empty()).then(|| {
            cx.spawn(async move |panel, cx| {
                for (index, (name, folder)) in wanted.iter().enumerate() {
                    let (folder, path) = (folder.clone(), name.1.clone());
                    let job = cx.update(|cx| {
                        let Decoder(decoder) = cx.default_global();
                        decoder.spawn(move |_| load_one(&folder, &path, space))
                    });
                    let picture = job.result().await;
                    let picture =
                        picture.unwrap_or_else(|| Err(strings::IMAGE_NOT_LOADED.to_owned()));
                    let taken = panel.update(cx, |panel, cx| {
                        let shown = &mut panel.pictures.shown;
                        let later = &wanted[index + 1..];
                        free(put(shown, name, picture, later), cx);
                        cx.notify();
                    });
                    if taken.is_err() {
                        break;
                    }
                }
            })
        });
        *self = Self { shown, loading };
    }

    /// Whether these are the images that it shows.
    pub fn are(&self, names: &[Name]) -> bool {
        names.len() == self.shown.len() && names.iter().all(|name| self.shown.contains_key(name))
    }

    /// Shows none of them any more. GPUI keeps the pixels of what a window
    /// painted until it hears that.
    pub fn release(&mut self, cx: &mut App) {
        let shown = std::mem::take(&mut self.shown);
        free(shown.into_values().filter_map(image), cx);
    }
}

fn image(shown: Shown) -> Option<Arc<RenderImage>> {
    match shown {
        Shown::Picture(image, ..) => Some(image),
        Shown::Text(_) => None,
    }
}

fn free(images: impl IntoIterator<Item = Arc<RenderImage>>, cx: &mut App) {
    for image in images {
        cx.drop_image(image, None);
    }
}

/// Shows what was loaded for `name`, if there is room for it beside the other
/// new ones. The images of the tree before that are `later` loaded anew stay as
/// far as there is room for them too. Returns the images that went.
fn put(
    shown: &mut HashMap<Name, Shown>,
    name: &Name,
    loaded: Result<Picture, String>,
    later: &[(Name, PathBuf)],
) -> Vec<Arc<RenderImage>> {
    let mut gone = Vec::new();
    gone.extend(shown.remove(name).and_then(image));
    let is_old = |name: &Name| later.iter().any(|(old, _)| old == name);
    let new = shown.iter().filter(|(name, _)| !is_old(name));
    let new: usize = new.map(|(_, shown)| shown.bytes()).sum();
    let now = match loaded {
        Err(reason) => Shown::Text(failure(&name.1, &reason)),
        Ok(Picture {
            frame,
            width,
            height,
        }) => {
            let size = frame.buffer().as_raw().len();
            if let Some(mut room) = MOST_BYTES.checked_sub(new.saturating_add(size)) {
                for (name, _) in later {
                    let old = shown.get(name).map_or(0, Shown::bytes);
                    if let Some(rest) = room.checked_sub(old) {
                        room = rest;
                    } else {
                        let old = shown.insert(name.clone(), Shown::Text(loading(&name.1)));
                        gone.extend(old.and_then(image));
                    }
                }
                Shown::Picture(Arc::new(RenderImage::new(vec![frame])), width, height)
            } else {
                Shown::Text(failure(&name.1, strings::IMAGE_TOO_LARGE))
            }
        }
    };
    shown.insert(name.clone(), now);
    gone
}

/// What to show for the images of `nodes` until they are there, and the ones to
/// load, each with its folder.
fn begin<'a>(
    nodes: impl IntoIterator<Item = &'a Node>,
    folders: &Folders,
) -> (HashMap<Name, Shown>, Vec<(Name, PathBuf)>) {
    let mut shown = HashMap::new();
    let mut wanted = Vec::new();
    for name in names(nodes) {
        let folder = match name.0 {
            ImageFolder::Plugin => &folders.plugin,
            ImageFolder::Document => &folders.document,
        };
        let text = if wanted.len() == MOST_PICTURES {
            failure(&name.1, strings::TOO_MANY_IMAGES)
        } else if let Some(folder) = folder {
            wanted.push((name.clone(), folder.clone()));
            loading(&name.1)
        } else {
            failure(&name.1, strings::NO_FOLDER_FOR_IMAGES)
        };
        shown.insert(name, Shown::Text(text));
    }
    (shown, wanted)
}

/// The images that the nodes name, each once.
pub fn names<'a>(nodes: impl IntoIterator<Item = &'a Node>) -> Vec<Name> {
    let mut names: Vec<Name> = Vec::new();
    // The trees of a view in parts can have more than 100,000.
    let mut known = HashSet::new();
    for node in nodes {
        if let NodeKind::Image(folder) = node.kind
            && known.insert((folder, node.text.as_str()))
        {
            names.push((folder, node.text.clone()));
        }
    }
    names
}

/// Loads the image in the folder, with a decoder that is Pleat itself.
fn load_one(folder: &Path, path: &str, space: Space) -> Result<Picture, String> {
    let program = std::env::current_exe();
    let program = program.map_err(|error| strings::cannot_find_program(&error))?;
    load(&program, folder, path, space)
}

/// What to show in the place of an image until it is there.
fn loading(path: &str) -> SharedString {
    strings::loading_image(&one_line(path)).into()
}

/// What to show in the place of the image. Both parts may have a text of the
/// file or of the plugin.
fn failure(path: &str, reason: &str) -> SharedString {
    format!("{}: {}", one_line(path), one_line(reason)).into()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use pleat_images::{Frame, Picture, RgbaImage};
    use pleat_plugins::{ImageFolder, Node, NodeKind, TextStyle};

    use super::{Folders, MOST_BYTES, MOST_PICTURES, Name, Shown, begin, failure, names, put};

    /// A plugin can fill a window with small parts that have 4,095 images each.
    #[test]
    fn many_images_are_found_at_once() {
        let node = |number: usize| Node {
            kind: NodeKind::Image(ImageFolder::Plugin),
            parent: Some(0),
            style: 0,
            text: format!("{number}.png"),
        };
        let nodes: Vec<_> = (0..130_000).map(node).collect();
        let begin = std::time::Instant::now();
        assert_eq!(names(nodes.iter().chain(&nodes)).len(), nodes.len());
        assert!(begin.elapsed().as_secs() < 5, "{:?}", begin.elapsed());
    }

    #[test]
    fn each_image_is_loaded_once() {
        let node = |kind, text: &str| Node {
            kind,
            parent: Some(0),
            style: 0,
            text: text.to_owned(),
        };
        let (plugin, document) = (ImageFolder::Plugin, ImageFolder::Document);
        let nodes = [
            node(NodeKind::Image(plugin), "b.png"),
            node(NodeKind::Text(TextStyle::PLAIN), "c.png"),
            node(NodeKind::Image(document), "b.png"),
            node(NodeKind::Image(plugin), "a.png"),
            node(NodeKind::Image(plugin), "b.png"),
        ];
        let expected = [(plugin, "b.png"), (document, "b.png"), (plugin, "a.png")];
        assert_eq!(
            names(&nodes),
            expected.map(|(folder, path)| (folder, path.to_owned()))
        );
    }

    #[test]
    fn a_panel_loads_a_limited_number_of_images() {
        let nodes = |folder| {
            let node = |index| Node {
                kind: NodeKind::Image(folder),
                parent: Some(0),
                style: 0,
                text: format!("{index}.png"),
            };
            (0..=MOST_PICTURES).map(node).collect::<Vec<_>>()
        };
        let folders = Folders {
            plugin: Some("plugin".into()),
            document: None,
        };
        let text = |shown: Option<&Shown>| match shown {
            Some(Shown::Text(text)) => text.to_string(),
            _ => String::new(),
        };
        let name = |folder, index| (folder, format!("{index}.png"));
        let plugin = ImageFolder::Plugin;
        let (shown, wanted) = begin(&nodes(plugin), &folders);
        assert_eq!(wanted.len(), MOST_PICTURES);
        assert_eq!(text(shown.get(&name(plugin, 0))), "Loading 0.png");
        let last = text(shown.get(&name(plugin, MOST_PICTURES)));
        assert_eq!(last, format!("{MOST_PICTURES}.png: too many images"));
        let document = ImageFolder::Document;
        let (shown, wanted) = begin(&nodes(document), &folders);
        assert_eq!(wanted, []);
        let first = text(shown.get(&name(document, 0)));
        assert_eq!(first, "0.png: the document has no folder yet");
    }

    fn picture(width: u32, height: u32) -> Picture {
        Picture {
            frame: Frame::new(RgbaImage::new(width, height)),
            width: 1.,
            height: 1.,
        }
    }

    fn name(path: &str) -> Name {
        (ImageFolder::Plugin, path.to_owned())
    }

    fn is_picture(shown: &HashMap<Name, Shown>, path: &str) -> bool {
        matches!(shown.get(&name(path)), Some(Shown::Picture(..)))
    }

    #[test]
    fn the_images_of_a_panel_have_limited_pixels() {
        let mut shown = HashMap::new();
        // 4 bytes for a pixel. The first two leave 4 bytes, and what is too
        // large takes nothing of them.
        let sizes = [
            (4096, 4095, true),
            (4095, 1, true),
            (2, 1, false),
            (1, 1, true),
            (1, 1, false),
        ];
        for (index, (width, height, fits)) in sizes.into_iter().enumerate() {
            let path = format!("{index}.png");
            put(&mut shown, &name(&path), Ok(picture(width, height)), &[]);
            assert_eq!(is_picture(&shown, &path), fits, "{index}");
        }
    }

    /// The images of the tree before count too, and make room.
    #[test]
    fn old_and_new_images_have_limited_pixels_together() {
        let later = |paths: &[&str]| {
            let paths = paths.iter().map(|path| (name(path), PathBuf::new()));
            paths.collect::<Vec<_>>()
        };
        let mut shown = HashMap::new();
        // Half of the room each.
        for path in ["a.png", "b.png"] {
            put(&mut shown, &name(path), Ok(picture(4096, 2048)), &[]);
        }
        // An image before both: the last one makes room.
        let old = later(&["a.png", "b.png"]);
        let gone = put(&mut shown, &name("new.png"), Ok(picture(4096, 2048)), &old);
        assert_eq!(gone.len(), 1);
        assert!(is_picture(&shown, "new.png") && is_picture(&shown, "a.png"));
        assert!(matches!(shown.get(&name("b.png")), Some(Shown::Text(_))));
        let bytes: usize = shown.values().map(Shown::bytes).sum();
        assert_eq!(bytes, MOST_BYTES);
        // One that is loaded anew takes the room that it had.
        let gone = put(
            &mut shown,
            &name("a.png"),
            Ok(picture(4096, 2048)),
            &old[1..],
        );
        assert_eq!(gone.len(), 1);
        assert!(is_picture(&shown, "new.png") && is_picture(&shown, "a.png"));
        // The new ones have all the room.
        put(&mut shown, &name("b.png"), Ok(picture(1, 1)), &[]);
        assert!(!is_picture(&shown, "b.png"));
        // One that is gone leaves its room.
        let gone = put(&mut shown, &name("a.png"), Err("gone".to_owned()), &[]);
        assert_eq!(gone.len(), 1);
        put(&mut shown, &name("b.png"), Ok(picture(1, 1)), &[]);
        assert!(is_picture(&shown, "b.png"));
    }

    #[test]
    fn a_failure_is_one_line() {
        assert_eq!(failure("a\nb.png", "not\nfound"), "a b.png: not found");
    }
}
