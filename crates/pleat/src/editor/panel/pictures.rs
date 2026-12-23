//! The images of a panel (plan increment 11c3, spec R-017). A thread reads
//! them, and a second process decodes each one, so neither the window nor the
//! text waits for them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;

use gpui::{Context, RenderImage, SharedString, Task};
use pleat_images::{Picture, Space, load};
use pleat_plugins::{ImageFolder, Node, NodeKind};

use super::{Panel, one_line};

/// The most different images that a panel shows.
const MOST_PICTURES: usize = 64;

/// The most bytes that their pixels have together.
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// One image at a time is loaded, whatever the number of windows: a decoder
/// takes a lot of memory. The panels take turns.
static LOADING: Queue = Queue::new();

/// Gives the turns in the order in which they were asked for. A mutex alone
/// may give the next turn to the thread that just had one, again and again.
struct Queue {
    /// The number of the next turn to give out, and of the one that runs.
    turns: Mutex<(u64, u64)>,
    ended: Condvar,
}

impl Queue {
    const fn new() -> Self {
        Self {
            turns: Mutex::new((0, 0)),
            ended: Condvar::new(),
        }
    }

    /// Waits for all the turns before this one. It ends when it is dropped.
    fn turn(&self) -> Turn<'_> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        let mine = turns.0;
        turns.0 += 1;
        let waiting = self.ended.wait_while(turns, |turns| turns.1 != mine);
        drop(waiting.unwrap_or_else(PoisonError::into_inner));
        Turn(self)
    }
}

struct Turn<'a>(&'a Queue);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let turns = self.0.turns.lock();
        turns.unwrap_or_else(PoisonError::into_inner).1 += 1;
        self.0.ended.notify_all();
    }
}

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
        let (shown, wanted) = begin(nodes, folders);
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

/// Loads each image and sends what to show, until nobody takes it any more.
fn load_all(
    wanted: Vec<(Name, PathBuf)>,
    space: Space,
    sender: &async_channel::Sender<(Name, Shown)>,
) {
    let program = std::env::current_exe();
    let mut room = Room(MOST_BYTES);
    for (name, folder) in wanted {
        let _turn = LOADING.turn();
        if sender.is_closed() {
            return;
        }
        let picture = match &program {
            Ok(program) => load(program, &folder, &name.1, space),
            Err(error) => Err(format!("cannot find the program: {error}")),
        };
        let shown = match picture {
            Ok(picture) => room.take(picture, &name.1),
            Err(reason) => Shown::Text(failure(&name.1, &reason)),
        };
        if sender.send_blocking((name, shown)).is_err() {
            return;
        }
    }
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
    use std::sync::{Mutex, PoisonError};
    use std::thread;

    use pleat_images::{Frame, Picture, RgbaImage};
    use pleat_plugins::{ImageFolder, Node, NodeKind};

    use super::{Folders, MOST_BYTES, MOST_PICTURES, Queue, Room, Shown, begin, failure, names};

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
    fn panels_take_turns() {
        let queue = Queue::new();
        let order = Mutex::new(Vec::new());
        let note = |who| {
            let mut order = order.lock().unwrap_or_else(PoisonError::into_inner);
            order.push(who);
        };
        let asked = || {
            let turns = queue.turns.lock();
            turns.unwrap_or_else(PoisonError::into_inner).0
        };
        thread::scope(|scope| {
            let first = queue.turn();
            scope.spawn(|| {
                let _turn = queue.turn();
                note("another panel");
            });
            while asked() < 2 {
                thread::yield_now();
            }
            drop(first);
            let _turn = queue.turn();
            note("the same panel");
        });
        let order = order.into_inner().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(order, ["another panel", "the same panel"]);
    }

    #[test]
    fn a_failure_is_one_line() {
        assert_eq!(failure("a\nb.png", "not\nfound"), "a b.png: not found");
    }
}
