//! The images of a panel (plan increment 11c3, spec R-017). A thread reads
//! them, and a second process decodes each one, so neither the window nor the
//! text waits for them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, Global, RenderImage, SharedString, Task};
use pleat_images::{Picture, Space, load};
use pleat_plugins::{ImageFolder, Node, NodeKind};
use pleat_workers::Workers;

use super::{Panel, one_line};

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
type Name = (ImageFolder, String);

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
    /// does not flicker with each edit. The rest of them go.
    pub fn follow(
        &mut self,
        nodes: &[Node],
        folders: &Folders,
        space: Space,
        cx: &mut Context<Panel>,
    ) {
        let (mut shown, wanted) = begin(nodes, folders);
        for (name, _) in &wanted {
            if let Some(Shown::Picture(..)) = self.shown.get(name) {
                shown.extend(self.shown.remove_entry(name));
            }
        }
        let loading = (!wanted.is_empty()).then(|| {
            cx.spawn(async move |panel, cx| {
                let mut room = Room(MOST_BYTES);
                for (name, folder) in wanted {
                    let path = name.1.clone();
                    let job = cx.update(|cx| {
                        let Decoder(decoder) = cx.default_global();
                        decoder.spawn(move |_| load_one(&folder, &path, space))
                    });
                    let picture = job.result().await;
                    let picture = picture.unwrap_or_else(|| Err("cannot be loaded".to_owned()));
                    let shown = match picture {
                        Ok(picture) => room.take(picture, &name.1),
                        Err(reason) => Shown::Text(failure(&name.1, &reason)),
                    };
                    let taken = panel.update(cx, |panel, cx| {
                        panel.pictures.shown.insert(name, shown);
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
}

/// What to show for the images of `nodes` until they are there, and the ones to
/// load, each with its folder.
fn begin(nodes: &[Node], folders: &Folders) -> (HashMap<Name, Shown>, Vec<(Name, PathBuf)>) {
    let mut shown = HashMap::new();
    let mut wanted = Vec::new();
    for name in names(nodes) {
        let folder = match name.0 {
            ImageFolder::Plugin => &folders.plugin,
            ImageFolder::Document => &folders.document,
        };
        let text = if wanted.len() == MOST_PICTURES {
            failure(&name.1, "too many images")
        } else if let Some(folder) = folder {
            wanted.push((name.clone(), folder.clone()));
            format!("Loading {}", one_line(&name.1)).into()
        } else {
            failure(&name.1, "the document has no folder yet")
        };
        shown.insert(name, Shown::Text(text));
    }
    (shown, wanted)
}

/// The images that the nodes name, each once.
fn names(nodes: &[Node]) -> Vec<Name> {
    let mut names: Vec<Name> = Vec::new();
    for node in nodes {
        if let NodeKind::Image(folder) = node.kind {
            let name = (folder, node.text.clone());
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// Loads the image in the folder, with a decoder that is Pleat itself.
fn load_one(folder: &Path, path: &str, space: Space) -> Result<Picture, String> {
    let program = std::env::current_exe();
    let program = program.map_err(|error| format!("cannot find the program: {error}"))?;
    load(&program, folder, path, space)
}

/// The bytes that the pixels of a panel's next images may have.
struct Room(usize);

impl Room {
    /// The picture, or why it is not shown, when there is no room for it.
    fn take(&mut self, picture: Picture, path: &str) -> Shown {
        let Picture {
            frame,
            width,
            height,
        } = picture;
        let Some(rest) = self.0.checked_sub(frame.buffer().as_raw().len()) else {
            return Shown::Text(failure(path, "too large with the other images"));
        };
        self.0 = rest;
        Shown::Picture(Arc::new(RenderImage::new(vec![frame])), width, height)
    }
}

/// What to show in the place of the image. Both parts may have a text of the
/// file or of the plugin.
fn failure(path: &str, reason: &str) -> SharedString {
    format!("{}: {}", one_line(path), one_line(reason)).into()
}

#[cfg(test)]
mod tests {
    use pleat_images::{Frame, Picture, RgbaImage};
    use pleat_plugins::{ImageFolder, Node, NodeKind};

    use super::{Folders, MOST_BYTES, MOST_PICTURES, Room, Shown, begin, failure, names};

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
            node(NodeKind::Text, "c.png"),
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

    #[test]
    fn the_images_of_a_panel_have_limited_pixels() {
        let mut room = Room(MOST_BYTES);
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
            let picture = Picture {
                frame: Frame::new(RgbaImage::new(width, height)),
                width: 1.,
                height: 1.,
            };
            let shown = room.take(picture, "a.png");
            assert_eq!(matches!(shown, Shown::Picture(..)), fits, "{index}");
        }
    }

    #[test]
    fn a_failure_is_one_line() {
        assert_eq!(failure("a\nb.png", "not\nfound"), "a b.png: not found");
    }
}
