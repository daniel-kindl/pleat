//! The host functions as a plugin uses them (`docs/abi/v1.md`, sections 8.4
//! and 8.5).

use std::collections::BTreeMap;
use std::marker::PhantomData;

use pleat_plugin_api::{
    Edit, EditResult, MAX_ERROR_LENGTH, Range, Record, Refusal as Error, Status, TextChunk, request,
};

use crate::json::{Fields, string, strings};
use crate::strings;
use crate::{Mode, Node, binding};

/// How many entries of a folder are read before the next question whether the call is
/// cancelled.
const ENTRIES_AT_A_TIME: usize = 256;

/// Pleat during one call into the plugin. Only the thread of the call can use
/// it.
#[derive(Debug)]
pub struct Host {
    call: u64,
    /// Neither `Send` nor `Sync` (section 8.2).
    thread: PhantomData<*const ()>,
}

/// Text of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The document's handle.
    pub document: u64,
    /// The revision the text is from.
    pub revision: u64,
    /// The offset of its first byte in the document.
    pub start: u64,
    /// The document's length in bytes.
    pub length: u64,
    /// The text.
    pub text: String,
}

impl Text {
    /// The offset after its last byte.
    #[must_use]
    pub const fn end(&self) -> u64 {
        self.start + self.text.len() as u64
    }
}

/// Where a highlighter can go on, as if it had read everything before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resumed {
    /// The first byte that it has not read.
    pub offset: u64,
    /// The state of the [`Mark`] there; none at the beginning of the document.
    pub state: Option<String>,
}

/// A place from which a highlighter can go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark<'a> {
    /// The place, as an offset in the document.
    pub offset: u64,
    /// How much of the document, from its beginning, says that this is the
    /// state there: all that the highlighter has looked at. It is more than the
    /// document's length if the highlighter looked for more text and found the
    /// end.
    pub seen: u64,
    /// What the highlighter has to know there, in its own words: at most 256
    /// bytes.
    pub state: &'a str,
}

/// What a panel or a surface is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    /// Its title.
    pub title: &'a str,
    /// The names of theme tokens that its nodes use by their index, 1 to 256.
    /// Without any, Pleat refuses each tree.
    pub styles: &'a [&'a str],
    /// Whether it shows the open document, so that Pleat asks for a new tree
    /// when the document has a new revision.
    pub document_bound: bool,
}

/// The side of the text on which a panel stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Below the list of the documents.
    Left,
    /// Where each other panel is.
    Right,
}

/// Which files have a language, by their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType<'a> {
    /// Its title.
    pub title: &'a str,
    /// The language, as a highlighter names it.
    pub language: &'a str,
    /// The ends of the files' names after a dot, such as `md` or `d.ts`,
    /// without regard to ASCII case.
    pub extensions: &'a [&'a str],
    /// The files' whole names, such as `Makefile`.
    pub names: &'a [&'a str],
}

/// Which documents a renderer shows, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Renderer<'a> {
    /// Its title.
    pub title: &'a str,
    /// The languages of the documents, 1 to 256.
    pub languages: &'a [&'a str],
    /// The modes that it has, at least one.
    pub modes: &'a [Mode],
    /// The names of theme tokens that its nodes use by their index, 1 to 256.
    /// Without any, Pleat refuses each tree.
    pub styles: &'a [&'a str],
    /// Whether it draws a document in parts, so that a long one is shown to its
    /// end. Then [`Plugin::outline`](crate::Plugin::outline) says where they are,
    /// and each [`render`](crate::Plugin::render) is for one of them.
    pub parts: bool,
}

/// Colors for Pleat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme<'a> {
    /// Its title.
    pub title: &'a str,
    /// Whether it is light or dark. Pleat's own theme of the same kind gives
    /// the tokens that are not in `tokens` their colors.
    pub appearance: Appearance,
    /// Names of theme tokens, each once and at most 1,024, with their colors
    /// as `#rrggbb` or `#rrggbbaa`.
    pub tokens: &'a [(&'a str, &'a str)],
}

/// What a [`Theme`] is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    /// Dark text on a light ground.
    Light,
    /// Light text on a dark ground.
    Dark,
}

/// The value of a setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Integer(i64),
    /// Another number.
    Number(f64),
    /// A text, also a date or a time.
    Text(String),
    /// A list or a table, as JSON.
    Json(String),
}

/// A service of another plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// Its handle, for [`Host::call_service`].
    pub handle: u64,
    /// The identifier of the plugin that provides it.
    pub provider: String,
    /// Its version.
    pub version: String,
}

/// A folder of the window that the user opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    /// Its handle, for [`Host::read_folder`].
    pub handle: u64,
    /// Its name, for the user.
    pub name: String,
    /// Where it is; none if the path is not valid Unicode.
    pub path: Option<String>,
    /// Whether it was not there when Pleat looked last.
    pub missing: bool,
}

/// A place in the text of a file. The text may have changed since the plugin
/// read it, so Pleat lowers each number to what exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextPlace {
    /// The line, from 1.
    pub line: u64,
    /// The bytes in the line before the place.
    pub column: u64,
    /// The bytes to select.
    pub length: u64,
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// What it is.
    pub kind: EntryKind,
    /// The bytes of a file, and 0 for all others.
    pub size: u64,
}

/// What an [`Entry`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A link, also to a folder. Pleat does not follow it.
    Link,
    /// Something else, such as a pipe.
    Other,
}

/// A part of the entries of a folder, in byte order of their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    /// The entries.
    pub entries: Vec<Entry>,
    /// How many entries of the whole folder no answer has: their names are not
    /// valid Unicode.
    pub skipped: u64,
    /// Whether there are others after these.
    pub more: bool,
}

/// How important a log message is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Something failed.
    Error = 1,
    /// Something may be wrong.
    Warn = 2,
    /// What happens.
    Info = 3,
    /// Details for the author of the plugin.
    Debug = 4,
}

impl Host {
    pub(crate) const fn new(call: u64) -> Self {
        Self {
            call,
            thread: PhantomData,
        }
    }

    /// Adds a command. Its identifier starts with the plugin's and a dot.
    /// Needs the capability `commands.register`.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because the user did not grant the
    /// capability.
    pub fn register_command(&self, id: &str, title: &str) -> Result<(), Error> {
        self.register("command", id, &format!(r#""title":{}"#, string(title)))
            .map(drop)
    }

    /// Adds a command as [`register_command`](Self::register_command) does,
    /// with a proposal for its shortcut, such as `ctrl+shift+u`. The shortcuts
    /// of the user and of Pleat win over it, and if two commands of plugins
    /// propose the same one, neither gets it.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_command_with_shortcut(
        &self,
        id: &str,
        title: &str,
        shortcut: &str,
    ) -> Result<(), Error> {
        let (title, shortcut) = (string(title), string(shortcut));
        let fields = format!(r#""title":{title},"shortcut":{shortcut}"#);
        self.register("command", id, &fields).map(drop)
    }

    /// Adds a highlighter for these languages. A [`HighlightSpan`] names one
    /// of `styles`, at most 256 names of theme tokens, by its index. Needs the
    /// capability `document.read`.
    ///
    /// [`HighlightSpan`]: crate::HighlightSpan
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_highlighter(
        &self,
        id: &str,
        languages: &[&str],
        styles: &[&str],
    ) -> Result<(), Error> {
        let more = format!(
            r#""languages":{},"styles":{}"#,
            strings(languages),
            strings(styles)
        );
        self.register("highlighter", id, &more).map(drop)
    }

    /// Adds a text transform. Needs the capabilities `document.read` and
    /// `document.edit`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_transform(&self, id: &str, title: &str) -> Result<(), Error> {
        self.register("transform", id, &format!(r#""title":{}"#, string(title)))
            .map(drop)
    }

    /// Adds a file type, which has at least one extension or name and at most
    /// 256 of each. If several match a file, a name comes before an extension
    /// and a longer extension before a shorter one. A lazy plugin also needs
    /// each extension as a trigger, `on_extension:<extension>`; no trigger is
    /// for a name. Needs the capability `document.read`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_file_type(&self, id: &str, file_type: &FileType) -> Result<(), Error> {
        let more = format!(
            r#""title":{},"language":{},"extensions":{},"names":{}"#,
            string(file_type.title),
            string(file_type.language),
            strings(file_type.extensions),
            strings(file_type.names)
        );
        self.register("file_type", id, &more).map(drop)
    }

    /// Adds a renderer, which shows a document in views beside its text or in
    /// place of it. Pleat asks for the tree of each view with
    /// [`Plugin::render`](crate::Plugin::render), which gets the handle of the
    /// view. A lazy plugin needs the languages or the modes as triggers, such
    /// as `on_language:markdown` or `on_view:preview`. Needs the capabilities
    /// `document.read` and `ui.render`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_renderer(&self, id: &str, renderer: &Renderer) -> Result<(), Error> {
        let modes: Vec<_> = renderer.modes.iter().map(|mode| mode.name()).collect();
        let parts = if renderer.parts {
            r#","parts":true"#
        } else {
            ""
        };
        let more = format!(
            r#""title":{},"languages":{},"modes":{},"styles":{}{parts}"#,
            string(renderer.title),
            strings(renderer.languages),
            strings(&modes),
            strings(renderer.styles)
        );
        self.register("renderer", id, &more).map(drop)
    }

    /// Adds a theme, which has an effect only when the user selects it. No
    /// trigger is for a theme, so its plugin has to start with Pleat. Needs
    /// the capability `ui.render`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_theme(&self, id: &str, theme: &Theme) -> Result<(), Error> {
        let appearance = match theme.appearance {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        };
        let tokens = theme.tokens.iter();
        let tokens: Vec<_> = tokens
            .map(|(name, color)| format!("{}:{}", string(name), string(color)))
            .collect();
        let more = format!(
            r#""title":{},"appearance":"{appearance}","tokens":{{{}}}"#,
            string(theme.title),
            tokens.join(",")
        );
        self.register("theme", id, &more).map(drop)
    }

    /// Adds a workspace provider, which keeps named sets of directories. Pleat
    /// asks it with [`Plugin::workspace`](crate::Plugin::workspace). No trigger
    /// is for a provider, so its plugin has to start with Pleat. Needs the
    /// capabilities `workspace.read` and `workspace.write`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_workspace_provider(&self, id: &str, title: &str) -> Result<(), Error> {
        let more = format!(r#""title":{}"#, string(title));
        self.register("workspace_provider", id, &more).map(drop)
    }

    /// Adds a panel and returns its handle. Needs the capability `ui.render`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_panel(&self, id: &str, view: &View) -> Result<u64, Error> {
        self.register_view("panel", id, view, "")
    }

    /// Adds a panel on this side of the text and returns its handle. `shortcut`
    /// proposes the keys that open it, as for
    /// [`register_command_with_shortcut`](Self::register_command_with_shortcut).
    /// Needs the capability `ui.render`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_panel_at(
        &self,
        id: &str,
        view: &View,
        side: Side,
        shortcut: Option<&str>,
    ) -> Result<u64, Error> {
        let side = match side {
            Side::Left => "left",
            Side::Right => "right",
        };
        let shortcut = shortcut.map(|keys| format!(r#","shortcut":{}"#, string(keys)));
        let more = format!(r#","side":"{side}"{}"#, shortcut.unwrap_or_default());
        self.register_view("panel", id, view, &more)
    }

    /// Adds a surface and returns its handle. Needs the capability
    /// `ui.render`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_surface(&self, id: &str, view: &View) -> Result<u64, Error> {
        self.register_view("surface", id, view, "")
    }

    /// Adds a service that other plugins can call, in this version. Needs the
    /// capability `services.provide`.
    ///
    /// # Errors
    ///
    /// As for [`register_command`](Self::register_command).
    pub fn register_service(&self, id: &str, version: &str) -> Result<(), Error> {
        let more = format!(r#""version":{}"#, string(version));
        self.register("service", id, &more).map(drop)
    }

    /// Reads text of a document. Needs the capability `document.read`.
    ///
    /// The text can end before `range` does: at the end of the document, or
    /// where a message is full, which is after about 1 MB. Read on from
    /// [`Text::end`]. If that is `range.start`, stop: the document has no more
    /// text, or `range` ends inside its first character. The text has the
    /// edits that this call made before.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because `range.revision` is neither 0
    /// nor the current revision.
    pub fn read_text(&self, range: Range) -> Result<Text, Error> {
        let result = self.request(request::TEXT_READ, &range.write())?;
        let chunk = TextChunk::read(&result)?;
        Ok(Text {
            document: chunk.document,
            revision: chunk.revision,
            start: chunk.start,
            length: chunk.length,
            text: chunk.text.to_owned(),
        })
    }

    /// Changes a document, and returns its new revision. Needs the capability
    /// `document.edit`. All edits of a call are one undo step.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because the document has another
    /// revision than `edit.base_revision`.
    pub fn edit(&self, edit: &Edit) -> Result<EditResult, Error> {
        EditResult::read(&self.request(request::EDIT, &edit.write())?)
    }

    /// Replaces what a panel, a surface or a view of a renderer shows. A view
    /// needs its document. `document` is the handle and
    /// the revision of the document that `root` was built from, if any. Needs
    /// the capability `ui.render`.
    ///
    /// # Errors
    ///
    /// The host refuses it, for example because the document has another
    /// revision.
    pub fn update_surface(
        &self,
        surface: u64,
        document: Option<(u64, u64)>,
        root: &Node,
    ) -> Result<(), Error> {
        let tree = root.write(surface, document);
        self.request(request::SURFACE_UPDATE, &tree).map(drop)
    }

    /// The value of `key` in the file with the plugin's settings,
    /// `config/plugins/<id>.toml`, or nothing without one. Ask for it when it
    /// is needed: the user can change the file while Pleat runs.
    ///
    /// # Errors
    ///
    /// [`Status::LimitExceeded`] if the value is longer than one message.
    pub fn setting(&self, key: &str) -> Result<Option<Setting>, Error> {
        let input = format!(r#"{{"keys":{}}}"#, strings(&[key]));
        let found = self.request(request::SETTINGS_GET, input.as_bytes())?;
        let values = Fields::read(&found)?.raw("values")?;
        let values = Fields::read(values.as_bytes())?;
        if !values.has(key) {
            return Ok(None);
        }
        let json = values.raw(key)?;
        let setting = match json {
            "true" => Setting::Bool(true),
            "false" => Setting::Bool(false),
            _ if json.starts_with('"') => Setting::Text(values.string(key)?),
            _ if json.starts_with(['{', '[']) => Setting::Json(json.to_owned()),
            _ => {
                let number = json.parse().map(Setting::Integer);
                let number = number.or_else(|_| json.parse().map(Setting::Number));
                number.map_err(|_| broken(strings::NO_SETTING))?
            }
        };
        Ok(Some(setting))
    }

    /// Everything that the plugin keeps, each key with its value as JSON. Needs
    /// the capability `storage.private`, as [`store`](Self::store) does.
    ///
    /// # Errors
    ///
    /// [`Status::Internal`] if Pleat cannot read the file.
    pub fn stored(&self) -> Result<BTreeMap<String, String>, Error> {
        let found = self.request(request::STORAGE_GET, b"{}")?;
        let values = Fields::read(&found)?.raw("values")?;
        let values = Fields::read(values.as_bytes())?.into_entries();
        Ok(values.map(|(key, json)| (key, json.to_owned())).collect())
    }

    /// Keeps values for the plugin alone, also after Pleat closes: each a key
    /// with its value as JSON, or without one to forget the key. The other keys
    /// stay. They are kept when the call succeeds.
    ///
    /// All of them together have at most 900,000 bytes.
    ///
    /// # Errors
    ///
    /// [`Status::LimitExceeded`] if there is no room, and [`Status::BadJson`]
    /// if a value is no JSON.
    pub fn store(&self, values: &[(&str, Option<&str>)]) -> Result<(), Error> {
        let values = values
            .iter()
            .map(|(key, json)| format!("{}:{}", string(key), json.unwrap_or("null")));
        let values = values.collect::<Vec<_>>().join(",");
        let input = format!(r#"{{"values":{{{values}}}}}"#);
        self.request(request::STORAGE_SET, input.as_bytes())
            .map(drop)
    }

    /// The folders that the user opened in the window, and not those that only
    /// a provider of workspaces named. The event `pleat.workspace.changed`
    /// tells a plugin that [subscribed](Self::subscribe) to it of a change. Needs
    /// the capability `workspace.read`, as [`read_folder`](Self::read_folder)
    /// does.
    ///
    /// # Errors
    ///
    /// The host refuses it.
    pub fn roots(&self) -> Result<Vec<Root>, Error> {
        let found = self.request(request::WORKSPACE_ROOTS, b"{}")?;
        let roots = Fields::read(&found)?.objects("roots")?;
        let roots = roots.into_iter().map(|root| {
            let has_path = root.raw("path")? != "null";
            Ok(Root {
                handle: root.handle("root")?,
                name: root.string("name")?,
                path: has_path.then(|| root.string("path")).transpose()?,
                missing: root.raw("missing")? == "true",
            })
        });
        roots.collect()
    }

    /// Lists the folder at `path` in `root`: at most 4,096 entries, those after
    /// the name `after`. `path` has `/` between its names on each system, and the
    /// empty one is `root` itself. It can take long, so do it in a
    /// [job](Self::spawn_job).
    ///
    /// # Errors
    ///
    /// [`Status::StaleHandle`] if the window does not have the folder any more,
    /// [`Status::NotFound`] if nothing is at `path`, and [`Status::Denied`] if
    /// the path has a link in it or the system refuses it. [`Status::Cancelled`] if
    /// Pleat does not need the result of this call any more.
    pub fn read_folder(
        &self,
        root: u64,
        path: &str,
        after: Option<&str>,
    ) -> Result<Listing, Error> {
        let (path, after) = (string(path), after.map_or("null".to_owned(), string));
        let input = format!(r#"{{"root":"{root:016x}","path":{path},"after":{after}}}"#);
        let found = self.request(request::FOLDER_READ, input.as_bytes())?;
        let fields = Fields::read(&found)?;
        let mut entries = Vec::new();
        for (index, entry) in fields.each_object("entries")?.enumerate() {
            // There may be thousands, which take long.
            if index % ENTRIES_AT_A_TIME == 0 && self.is_cancelled() {
                return Err(Error::new(Status::Cancelled, String::new()));
            }
            let entry = entry?;
            entries.push(Entry {
                name: entry.string("name")?,
                kind: match &*entry.name("kind")? {
                    "file" => EntryKind::File,
                    "folder" => EntryKind::Folder,
                    "link" => EntryKind::Link,
                    _ => EntryKind::Other,
                },
                size: entry.integer("size")?,
            });
        }
        Ok(Listing {
            entries,
            skipped: fields.integer("skipped")?,
            more: fields.raw("more")? == "true",
        })
    }

    /// The bytes of the file at `path` in `root` from `offset` on: at most
    /// `length`, and at most the message limit. None are left at the end of the
    /// file. The user may have changed the text of an open document since it was
    /// saved. It can take long, so do it in a [job](Self::spawn_job).
    ///
    /// # Errors
    ///
    /// As for [`read_folder`](Self::read_folder), and [`Status::InvalidArgument`]
    /// if it is no file.
    pub fn read_file(
        &self,
        root: u64,
        path: &str,
        offset: u64,
        length: u64,
    ) -> Result<Vec<u8>, Error> {
        let path = string(path);
        let input = format!(
            r#"{{"root":"{root:016x}","path":{path},"offset":{offset},"length":{length}}}"#
        );
        self.request(request::FILE_READ, input.as_bytes())
    }

    /// Selects a range of the active document after the call, with the keyboard
    /// in its text. `revision` is the one that the call sees, after its own edits.
    /// Only [`Plugin::command`] and [`Plugin::action`] can do this, and a call
    /// that opens a document cannot. Needs the capability `document.read`.
    ///
    /// [`Plugin::command`]: crate::Plugin::command
    /// [`Plugin::action`]: crate::Plugin::action
    ///
    /// # Errors
    ///
    /// The range is not in the text or its ends are inside of characters, or the
    /// revision is another one.
    pub fn select(
        &self,
        document: u64,
        revision: u64,
        range: std::ops::Range<u64>,
    ) -> Result<(), Error> {
        let std::ops::Range { start, end } = range;
        let input = format!(
            r#"{{"document":"{document:016x}","revision":{revision},"start":{start},"end":{end}}}"#
        );
        self.request(request::DOCUMENT_SELECT, input.as_bytes())
            .map(drop)
    }

    /// Shows the file at `path` in `root` after the call, with the keyboard in its
    /// text. Selects `place`, if there is one. Only [`Plugin::command`] and
    /// [`Plugin::action`] can do this, once in a call. Needs the capability
    /// `workspace.read`.
    ///
    /// [`Plugin::command`]: crate::Plugin::command
    /// [`Plugin::action`]: crate::Plugin::action
    ///
    /// # Errors
    ///
    /// As for [`read_folder`](Self::read_folder), and [`Status::Denied`] in
    /// another call. The plugin does not hear if Pleat cannot show the text.
    pub fn open_document(
        &self,
        root: u64,
        path: &str,
        place: Option<TextPlace>,
    ) -> Result<(), Error> {
        let path = string(path);
        let TextPlace {
            line,
            column,
            length,
        } = place.unwrap_or(TextPlace {
            line: 0,
            column: 0,
            length: 0,
        });
        let input = format!(
            r#"{{"root":"{root:016x}","path":{path},"line":{line},"column":{column},"length":{length}}}"#
        );
        self.request(request::DOCUMENT_OPEN, input.as_bytes())
            .map(drop)
    }

    /// Finds a service of another plugin. `version` is a requirement as Cargo
    /// has it, such as `^1.2`. Needs the capability `services.call`.
    ///
    /// # Errors
    ///
    /// [`Status::NotFound`] if no plugin provides it, and
    /// [`Status::Incompatible`] if none does in such a version.
    pub fn find_service(&self, service: &str, version: &str) -> Result<Service, Error> {
        let input = format!(
            r#"{{"service":{},"version":{}}}"#,
            string(service),
            string(version)
        );
        let found = self.request(request::SERVICE_FIND, input.as_bytes())?;
        let fields = Fields::read(&found)?;
        Ok(Service {
            handle: fields.handle("handle")?,
            provider: fields.string("provider")?,
            version: fields.string("version")?,
        })
    }

    /// Calls a method of a service and returns the JSON object it answers
    /// with. `params` is a JSON object. Needs the capability `services.call`.
    ///
    /// # Errors
    ///
    /// [`Status::PluginFailed`] with the message of the service's plugin if
    /// the service fails; [`Status::StaleHandle`] if that plugin stopped or
    /// started anew, so find it again; [`Status::Reentrant`] if it is this
    /// one, or waits for it; [`Status::Denied`] without the capability.
    pub fn call_service(&self, service: u64, method: &str, params: &str) -> Result<String, Error> {
        let input = format!(
            r#"{{"handle":"{service:016x}","method":{},"params":{params}}}"#,
            string(method)
        );
        let output = self.request(request::SERVICE_CALL, input.as_bytes())?;
        String::from_utf8(output).map_err(|_| broken(strings::NOT_UTF_8_ANSWER))
    }

    /// Asks for the events of this name, which
    /// [`Plugin::event`](crate::Plugin::event) then receives. Needs the
    /// capability `events.subscribe`.
    ///
    /// # Errors
    ///
    /// The host refuses it.
    pub fn subscribe(&self, event: &str) -> Result<(), Error> {
        let input = format!(r#"{{"event":{}}}"#, string(event));
        self.request(request::EVENT_SUBSCRIBE, input.as_bytes())
            .map(drop)
    }

    /// Sends an event to the plugins that asked for it, after this call
    /// succeeded. Its name starts with the plugin's and a dot, and `payload`
    /// is a JSON object. Needs the capability `events.publish`.
    ///
    /// # Errors
    ///
    /// The host refuses it.
    pub fn publish(&self, event: &str, payload: &str) -> Result<(), Error> {
        let input = format!(r#"{{"event":{},"payload":{payload}}}"#, string(event));
        self.request(request::EVENT_PUBLISH, input.as_bytes())
            .map(drop)
    }

    /// Runs [`Plugin::job`](crate::Plugin::job) once on another thread, after
    /// this call succeeded, and returns the job's handle. `params` is a JSON
    /// object. [`Plugin::job_finished`](crate::Plugin::job_finished) hears how
    /// it ended. One job of a plugin runs at a time. Needs the capability
    /// `jobs.spawn`.
    ///
    /// # Errors
    ///
    /// [`Status::LimitExceeded`] if too many jobs of the plugin wait.
    pub fn spawn_job(&self, name: &str, params: &str) -> Result<u64, Error> {
        let input = format!(r#"{{"name":{},"params":{params}}}"#, string(name));
        let spawned = self.request(request::JOB_SPAWN, input.as_bytes())?;
        Fields::read(&spawned)?.handle("job")
    }

    /// Cancels a job of the plugin that has not begun, at once. Needs the
    /// capability `jobs.spawn`.
    ///
    /// # Errors
    ///
    /// [`Status::StaleHandle`] if the job has ended.
    pub fn cancel_job(&self, job: u64) -> Result<(), Error> {
        let input = format!(r#"{{"job":"{job:016x}"}}"#);
        self.request(request::JOB_CANCEL, input.as_bytes())
            .map(drop)
    }

    /// Where a highlighter can go on: the last of its marks before the part
    /// that Pleat still has. Only for [`Plugin::highlight`]. Needs the
    /// capability `document.read`.
    ///
    /// # Errors
    ///
    /// [`Status::Unsupported`] in another call.
    ///
    /// [`Plugin::highlight`]: crate::Plugin::highlight
    pub fn resume_highlight(&self) -> Result<Resumed, Error> {
        let output = self.request(request::HIGHLIGHT_RESUME, b"{}")?;
        let fields = Fields::read(&output)?;
        let has_state = fields.raw("state")? != "null";
        Ok(Resumed {
            offset: fields.integer("offset")?,
            state: has_state.then(|| fields.string("state")).transpose()?,
        })
    }

    /// Keeps places from which a highlighter can go on, sorted, at most 1,024
    /// and once in a call. Pleat drops the ones that an edit makes wrong. With
    /// `again`, the call has not reached the part: it returns no spans, one of
    /// the marks is nearer to the part than where it began, and Pleat asks
    /// again. Needs the capability `document.read`.
    ///
    /// # Errors
    ///
    /// [`Status::InvalidArgument`] if a mark is not in the text or not after the
    /// one before it.
    pub fn keep_marks(&self, marks: &[Mark], again: bool) -> Result<(), Error> {
        let marks = marks.iter().map(|mark| {
            format!(
                r#"{{"offset":{},"seen":{},"state":{}}}"#,
                mark.offset,
                mark.seen,
                string(mark.state)
            )
        });
        let marks = marks.collect::<Vec<_>>().join(",");
        let input = format!(r#"{{"marks":[{marks}],"again":{again}}}"#);
        self.request(request::HIGHLIGHT_KEEP, input.as_bytes())
            .map(drop)
    }

    /// Writes to Pleat's local log. A message longer than 4,096 bytes is cut.
    ///
    /// # Errors
    ///
    /// The message has a U+0000 or starts with a byte order mark.
    pub fn log(&self, level: Level, message: &str) -> Result<(), Error> {
        binding::log(self.call, level as u32, message.as_bytes()).map_err(|code| {
            Error::new(
                Status::from_code(code).unwrap_or(Status::Internal),
                strings::LOG_NOT_TAKEN.to_owned(),
            )
        })
    }

    /// Whether Pleat no longer needs the result of this call. A long one
    /// should ask now and then, and end with [`Status::Cancelled`].
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        binding::is_cancelled(self.call) == 1
    }

    /// Adds a contribution and returns the host's answer.
    fn register(&self, point: &str, id: &str, more: &str) -> Result<Vec<u8>, Error> {
        let input = format!(r#"{{"point":"{point}","id":{},{more}}}"#, string(id));
        self.request(request::REGISTER, input.as_bytes())
    }

    /// `more` are further fields, each with a comma before it.
    fn register_view(&self, point: &str, id: &str, view: &View, more: &str) -> Result<u64, Error> {
        let more = format!(
            r#""title":{},"styles":{},"document_bound":{}{more}"#,
            string(view.title),
            strings(view.styles),
            view.document_bound
        );
        Fields::read(&self.register(point, id, &more)?)?.handle("handle")
    }

    /// Runs a request and returns its result.
    fn request(&self, kind: u32, input: &[u8]) -> Result<Vec<u8>, Error> {
        let length = binding::request(self.call, kind, input).map_err(|code| self.error(code))?;
        read_all(length, |buffer| binding::result_read(self.call, buffer))
    }

    /// The error of the request that just failed with `code`.
    fn error(&self, code: i32) -> Error {
        let mut message = vec![0; MAX_ERROR_LENGTH];
        let length = binding::error_get(self.call, &mut message).unwrap_or(0);
        message.truncate(length);
        Error::new(
            Status::from_code(code).unwrap_or(Status::Internal),
            String::from_utf8_lossy(&message).into_owned(),
        )
    }

    /// The input of the invocation.
    pub(crate) fn input(&self, length: u32) -> Result<Vec<u8>, Error> {
        read_all(length, |buffer| binding::input_read(self.call, buffer))
    }

    /// Gives the host the output of the invocation.
    pub(crate) fn output(&self, output: &[u8]) -> Result<(), Error> {
        binding::output_write(self.call, output).map_err(|code| {
            Error::new(
                Status::from_code(code).unwrap_or(Status::Internal),
                strings::OUTPUT_NOT_TAKEN.to_owned(),
            )
        })
    }

    /// Sets the message of the error that the call returns.
    pub(crate) fn fail(&self, error: &Error) {
        // Without the message, the status still says what happened.
        let _ = binding::error_set(self.call, message(&error.to_string()).as_bytes());
    }
}

/// What the host takes of a message (section 3.3): its first 4,096 bytes, as
/// whole characters, without a byte order mark and U+0000.
fn message(text: &str) -> String {
    let text = text.replace('\0', "");
    let text = text.trim_start_matches('\u{feff}');
    let end = text.floor_char_boundary(MAX_ERROR_LENGTH);
    text[..end].to_owned()
}

/// Reads all of `length` bytes with `read`, which returns how many it copied.
fn read_all(
    length: u32,
    read: impl FnOnce(&mut [u8]) -> Result<usize, i32>,
) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; length as usize];
    match read(&mut bytes) {
        Ok(copied) if copied == bytes.len() => Ok(bytes),
        Ok(_) => Err(broken(strings::GAVE_LESS)),
        Err(code) => Err(broken(&strings::refused_to_be_read(&code))),
    }
}

/// The host breaks the ABI.
fn broken(reason: &str) -> Error {
    Error::new(Status::Internal, reason.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{MAX_ERROR_LENGTH, message};

    #[test]
    fn a_message_is_what_the_host_takes() {
        assert_eq!(
            message("\u{feff}\0\u{feff}no such \u{e9}\0"),
            "no such \u{e9}"
        );
        let longest = "a".repeat(MAX_ERROR_LENGTH);
        assert_eq!(message(&longest), longest);
        // The last character has two bytes, and one of them fits.
        let longer = "a".repeat(MAX_ERROR_LENGTH - 1) + "\u{e9}";
        assert_eq!(message(&longer), longest[1..]);
    }
}
