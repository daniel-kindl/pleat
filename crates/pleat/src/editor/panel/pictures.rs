//! The images of a panel (plan increment 11c3, spec R-017). A thread reads
//! them, and a second process decodes each one, so neither the window nor the
//! text waits for them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use gpui::{Context, RenderImage, SharedString, Task};
use pleat_images::{Picture, Space, load};
use pleat_plugins::{ImageFolder, Node, NodeKind};

use super::{Panel, one_line};

/// The most different images that a panel shows.
const MOST_PICTURES: usize = 64;

/// The most bytes that their pixels have together.
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// One panel at a time loads its images, so a file that keeps its decoder
/// busy does so once.
static LOADING: Mutex<()> = Mutex::new(());

/// The folder that the path of an image begins at, and the path.
type Name = (ImageFolder, String);

/// Where the images of a tree are.
#[derive(Debug, Default)]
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
    /// Takes them from the thread, which stops once this is gone.
    #[expect(dead_code, reason = "to drop it ends the loading")]
    loading: Option<Task<()>>,
}

impl Pictures {
    /// What to show for the image node.
    pub fn get(&self, folder: ImageFolder, path: &str) -> Option<&Shown> {
        self.shown.get(&(folder, path.to_owned()))
    }

    /// Begins to load the images of `nodes`, in the order they have there.
    /// The ones of an older tree go.
    pub fn of(nodes: &[Node], folders: &Folders, space: Space, cx: &mut Context<Panel>) -> Self {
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
        let loading = (!wanted.is_empty()).then(|| {
            let (sender, loaded) = async_channel::unbounded();
            thread::spawn(move || load_all(wanted, space, &sender));
            cx.spawn(async move |panel, cx| {
                while let Ok((name, shown)) = loaded.recv().await {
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
        Self { shown, loading }
    }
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

/// Loads each image and sends what to show, until nobody takes it any more.
fn load_all(
    wanted: Vec<(Name, PathBuf)>,
    space: Space,
    sender: &async_channel::Sender<(Name, Shown)>,
) {
    let _one = LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    let program = std::env::current_exe();
    let mut bytes = 0;
    for (name, folder) in wanted {
        if sender.is_closed() {
            return;
        }
        let picture = match &program {
            Ok(program) => load(program, &folder, &name.1, space),
            Err(error) => Err(format!("cannot find the program: {error}")),
        };
        let shown = match picture {
            Ok(picture) => {
                bytes += picture.frame.buffer().as_raw().len();
                picture_or_text(picture, &name.1, bytes)
            }
            Err(reason) => Shown::Text(failure(&name.1, &reason)),
        };
        if sender.send_blocking((name, shown)).is_err() {
            return;
        }
    }
}

/// The picture, unless it is one too much: `bytes` have the pixels up to it.
fn picture_or_text(picture: Picture, path: &str, bytes: usize) -> Shown {
    if bytes > MOST_BYTES {
        return Shown::Text(failure(path, "too large with the other images"));
    }
    let Picture {
        frame,
        width,
        height,
    } = picture;
    Shown::Picture(Arc::new(RenderImage::new(vec![frame])), width, height)
}

/// What to show in the place of the image. Both parts may have a text of the
/// file or of the plugin.
fn failure(path: &str, reason: &str) -> SharedString {
    format!("{}: {}", one_line(path), one_line(reason)).into()
}

#[cfg(test)]
mod tests {
    use pleat_plugins::{ImageFolder, Node, NodeKind};

    use super::{failure, names};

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
    fn a_failure_is_one_line() {
        assert_eq!(failure("a\nb.png", "not\nfound"), "a b.png: not found");
    }
}
