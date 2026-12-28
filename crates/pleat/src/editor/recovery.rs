//! Recovery checkpoints in the editor (plan increment 8d, spec R-009): when
//! to write them, the warning while edits are not protected, and the offer
//! to recover the edits a crashed session left.
//!
//! The store is [`pleat_files::recovery`]. Checkpoints are written on the
//! background executor, so a large document never stalls typing.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, Global, Window};
use pleat_files::recovery::{Checkpoint, DocumentId, Orphan, Outcome, Schedule, Store};
use pleat_kernel::Buffer;

use super::banner::{self, Banner};
use super::windows::{document_showing, documents};
use super::{DiscardRecovery, Editor, Recover};
use crate::config::Config;
use crate::log::{self, Field};
use crate::startup::ReadOnly;
use crate::strings;

/// Names the store's folder in place of `data/recovery` in the installation
/// directory, for the smoke suite and the benchmark harness, whose runs must
/// not see each other's checkpoints.
const DIRECTORY_ENV: &str = "PLEAT_RECOVERY_DIR";

/// The store, shared with the background writes. None once the session is
/// closed.
type Shared = Arc<Mutex<Option<Store>>>;

/// How long the app waits for its sessions to close when it quits: longer
/// than a slow disk takes, and less than a later launch waits for this
/// process to end.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);

/// The sessions of this process that may still be open, one for each window
/// shown.
#[derive(Default)]
struct Sessions(Vec<Shared>);

impl Global for Sessions {}

impl Sessions {
    /// Adds a new window's session and drops those that have closed. One in
    /// use counts as open.
    fn add(&mut self, store: Shared) {
        self.0
            .retain(|store| store.try_lock().map_or(true, |store| store.is_some()));
        self.0.push(store);
    }

    /// Ends every session and waits until they have ended, together up to
    /// `limit`. It closes them, but the ones in `kept` stay as a crash leaves
    /// them, with their last checkpoint, so the next launch offers it.
    /// Returns whether all have ended.
    fn end(self, mut kept: Vec<Kept>, limit: Duration) -> bool {
        // Starting the threads takes part of the limit too.
        let begun = Instant::now();
        let (ending, ended) = mpsc::channel::<()>();
        let mut started_all = true;
        for store in self.0 {
            let ending = ending.clone();
            let last = kept
                .iter()
                .position(|kept| Arc::ptr_eq(&kept.store, &store))
                .map(|index| kept.swap_remove(index));
            // A thread of its own: GPUI's executor may have no free one, and
            // one that waits for a stuck disk must not hold the others.
            let started = std::thread::Builder::new()
                .name("recovery-close".to_owned())
                .spawn(move || {
                    match last {
                        Some(last) => last.keep(),
                        None => close(&store),
                    }
                    drop(ending);
                });
            if let Err(error) = started {
                eprintln!("pleat: cannot close the recovery session: {error}");
                log::warning(
                    "cannot close the recovery session",
                    &[("error", Field::Io(&error))],
                );
                started_all = false;
            }
        }
        drop(ending);
        // Nothing is sent: the channel ends with the last thread.
        let ended = ended.recv_timeout(limit.saturating_sub(begun.elapsed()))
            == Err(RecvTimeoutError::Disconnected);
        started_all && ended
    }
}

/// A session with edits that nobody chose to discard, and their text.
struct Kept {
    store: Shared,
    document: DocumentId,
    revision: u64,
    checkpoint: Checkpoint,
}

impl Kept {
    /// Writes the last checkpoint and ends the session without closing it.
    fn keep(self) {
        let Some(mut store) = lock(&self.store).take() else {
            return;
        };
        // The user discarded or saved the documents shown before. A task that
        // removes their checkpoints may still wait for the store.
        if let Err(error) = store.forget_before(self.document) {
            eprintln!("pleat: cannot remove a recovery checkpoint: {error}");
            log::warning(
                "cannot remove a recovery checkpoint",
                &[("error", Field::Io(&error))],
            );
        }
        match store.checkpoint(self.document, self.revision, self.checkpoint) {
            // Stale: this text has its checkpoint already.
            Ok(Outcome::Written | Outcome::Stale) => {}
            Ok(Outcome::Skipped(_)) => {
                eprintln!("pleat: cannot keep the latest edits: the recovery storage is full");
                log::error(
                    "cannot keep the latest edits: the recovery storage is full",
                    &[],
                );
            }
            Err(error) => {
                eprintln!("pleat: cannot keep the latest edits: {error}");
                log::error(
                    "cannot keep the latest edits",
                    &[("error", Field::Io(&error))],
                );
            }
        }
    }
}

/// Ends the recovery sessions when the app quits. It blocks in the hook
/// itself, since GPUI drops what a hook returns after 200 ms, which a slow
/// disk can exceed. The hook is the app's, so it also runs after the windows
/// are gone.
///
/// A window that the user closed has no edits to keep. One that is still open
/// did not get that choice, as when the user signs out of Windows: its edits
/// are offered at the next launch. So are those of a close cut short.
pub fn end_at_quit(cx: &App) {
    cx.on_app_quit(|cx| {
        let mut kept = Vec::new();
        for (_, editor) in documents(cx) {
            kept.extend(editor.update(cx, |editor, _| editor.keep_edits()));
        }
        if !std::mem::take(cx.default_global::<Sessions>()).end(kept, CLOSE_LIMIT) {
            eprintln!(
                "pleat: a recovery session did not end within {} s: the next \
                 launch may offer discarded edits, or an older state of kept ones",
                CLOSE_LIMIT.as_secs()
            );
            log::warning("a recovery session did not end in time", &[]);
        }
        std::future::ready(())
    })
    .detach();
}

/// The recovery state of the editor's document.
pub struct Recovery {
    store: Option<Shared>,
    /// The most bytes that the store holds.
    cap: u64,
    /// The shown document's number; each document shown gets a new one.
    document: DocumentId,
    schedule: Schedule,
    /// Whether a timer task waits for the schedule's deadline.
    timer_running: bool,
    /// Why edits are not protected, until they are: persistent, so other
    /// messages do not replace it.
    warning: Option<String>,
    /// What crashed sessions left, newest first, with the name the offer
    /// shows; the first one is offered.
    offers: Vec<(Orphan, String)>,
    /// How many checkpoints were written, for the smoke driver.
    written: u64,
    /// The revision at which the shown document was last saved, if it was:
    /// a checkpoint of that revision or an earlier one that ends later
    /// changes nothing, since the save protects its text.
    saved: Option<u64>,
    /// Whether the store closes with the document.
    closes: bool,
}

impl Recovery {
    /// Opens this installation's store, which holds as many bytes as the settings
    /// say. Without a store, editing works and a warning says that recovery is off.
    /// A read-only installation has none (spec R-001).
    pub fn start(cx: &App) -> Self {
        // Every window says so (R-001).
        if ReadOnly::now(cx) {
            return Self::none();
        }
        let cap = Config::settings(cx).recovery_cap;
        let root = match crate::data::path(DIRECTORY_ENV, "recovery") {
            Ok(root) => root,
            Err(error) => return Self::off(strings::recovery_is_off(&error)),
        };
        match Store::open(&root, cap) {
            Ok(store) => Self {
                store: Some(Arc::new(Mutex::new(Some(store)))),
                cap,
                ..Self::off(String::new())
            },
            Err(error) => Self::off(strings::recovery_is_off(&strings::cannot_use(
                &root.display(),
                &error,
            ))),
        }
    }

    /// No recovery and no warning: the Compare window, which shows a file
    /// as it is on disk and has nothing to protect.
    pub(super) fn none() -> Self {
        Self::off(String::new())
    }

    fn off(warning: String) -> Self {
        Self {
            store: None,
            cap: 0,
            document: DocumentId(1),
            schedule: Schedule::default(),
            timer_running: false,
            warning: (!warning.is_empty()).then_some(warning),
            offers: Vec::new(),
            written: 0,
            saved: None,
            closes: false,
        }
    }

    /// What crashed sessions left, newest first, each with its file.
    fn orphans(&self) -> Vec<(Orphan, io::Result<Option<PathBuf>>)> {
        let Some(store) = &self.store else {
            return Vec::new();
        };
        let orphans = lock(store).as_ref().map_or(Ok(Vec::new()), Store::orphans);
        let orphans = orphans.unwrap_or_else(|error| {
            eprintln!("pleat: cannot read the recovery checkpoints: {error}");
            log::warning(
                "cannot read the recovery checkpoints",
                &[("error", Field::Io(&error))],
            );
            Vec::new()
        });
        let orphans = orphans.into_iter();
        let orphans = orphans.map(|orphan| {
            let path = orphan.path();
            (orphan, path)
        });
        orphans.collect()
    }
}

/// Offers what crashed sessions left, once at the start: in the document of its
/// file if that is open, else in `shown`.
pub fn offer_edits(shown: &Entity<Editor>, cx: &mut App) {
    for (orphan, path) in shown.read(cx).recovery.orphans() {
        let name = match &path {
            Ok(Some(path)) => path.display().to_string(),
            Ok(None) => strings::AN_UNTITLED_DOCUMENT.to_owned(),
            Err(_) => strings::A_DOCUMENT.to_owned(),
        };
        let path = path.ok().flatten();
        let document = path.and_then(|path| document_showing(&path, None, cx));
        let documents = documents(cx).into_iter().map(|(_, editor)| editor);
        let editor = document.and_then(|(_, document)| {
            let mut documents = documents;
            documents.find(|editor| editor.entity_id() == document)
        });
        editor.as_ref().unwrap_or(shown).update(cx, |editor, cx| {
            editor.recovery.offers.push((orphan, name));
            cx.notify();
        });
    }
}

/// What a checkpoint's outcome does to the warning.
#[derive(Debug, PartialEq, Eq)]
enum WarningChange {
    /// The edits are protected: no warning.
    Clear,
    /// The edits are not protected, and why.
    Set(String),
    /// Nothing changed: a stale checkpoint.
    Keep,
}

fn warning_after(
    outcome: &io::Result<Outcome>,
    superseded: bool,
    name: &str,
    cap: u64,
) -> WarningChange {
    if superseded {
        return WarningChange::Keep;
    }
    let reason = match outcome {
        Ok(Outcome::Written) => return WarningChange::Clear,
        Ok(Outcome::Stale) => return WarningChange::Keep,
        Ok(Outcome::Skipped(_)) => strings::recovery_storage_is_full(&(cap / 1_000_000)),
        Err(error) => strings::cannot_write_checkpoint(error),
    };
    WarningChange::Set(strings::warning(&strings::not_protected(&reason, &name)))
}

/// What F9 got from the first offer.
#[derive(Debug)]
enum Taken {
    /// Its text: the offer is taken.
    Recovered(Orphan, Checkpoint),
    /// Another launch, offered the same edits, recovered or discarded them:
    /// the offer is dropped, so the next one comes up.
    Gone,
    /// It cannot be read now: the offer stays.
    Failed(io::Error),
}

/// Reads the first offer, which must exist, and takes it out unless it
/// failed.
fn take_offer(offers: &mut Vec<(Orphan, String)>) -> Taken {
    match offers[0].0.read() {
        Ok(checkpoint) => Taken::Recovered(offers.remove(0).0, checkpoint),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            offers.remove(0);
            Taken::Gone
        }
        Err(error) => Taken::Failed(error),
    }
}

/// The status after Shift+F9: the edits stay offered when they could not go.
/// Whether a deleted file's text needs a new recovery document: only when
/// the store counts its revision as saved, so a checkpoint of it would be
/// stale. Edits keep their document, whose last checkpoint the next one
/// replaces, also when the store is full.
fn deleted_needs_new_document(saved: Option<u64>, revision: u64) -> bool {
    saved.is_some_and(|saved| saved >= revision)
}

fn discard_status(result: &io::Result<()>) -> String {
    match result {
        Ok(()) => strings::DISCARDED.to_owned(),
        Err(error) => strings::cannot_discard(error),
    }
}

/// Closes the session, once. It holds the store until it is closed, so a
/// second call returns only then.
fn close(store: &Shared) {
    let mut store = lock(store);
    if let Some(store) = store.take()
        && let Err(error) = store.close()
    {
        eprintln!("pleat: cannot close the recovery session: {error}");
        log::warning(
            "cannot close the recovery session",
            &[("error", Field::Io(&error))],
        );
    }
}

fn lock(store: &Shared) -> MutexGuard<'_, Option<Store>> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Editor {
    /// The text changed: a checkpoint is due soon, if the text differs from
    /// the file.
    pub(super) fn schedule_checkpoint(&mut self, cx: &mut Context<Self>) {
        if !self.is_modified() {
            return;
        }
        self.recovery.schedule.edited(Instant::now());
        self.run_checkpoint_timer(cx);
    }

    /// Starts the one task that waits for the schedule's deadlines, unless
    /// it runs. It ends when no edit waits, so an idle editor runs no timer.
    fn run_checkpoint_timer(&mut self, cx: &mut Context<Self>) {
        let Some(mut deadline) = self.recovery.schedule.deadline() else {
            return;
        };
        if self.recovery.timer_running || self.recovery.store.is_none() {
            return;
        }
        self.recovery.timer_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                let wait = deadline.saturating_duration_since(Instant::now());
                cx.background_executor().timer(wait).await;
                let next = this.update(cx, Self::checkpoint_if_due);
                match next {
                    Ok(Some(next)) => deadline = next,
                    Ok(None) | Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// Writes a checkpoint if one is due; returns the next deadline, or None
    /// when no edit waits.
    fn checkpoint_if_due(&mut self, cx: &mut Context<Self>) -> Option<Instant> {
        if self.recovery.schedule.is_due(Instant::now()) {
            self.checkpoint(cx);
        }
        let next = self.recovery.schedule.deadline();
        if next.is_none() {
            self.recovery.timer_running = false;
        }
        next
    }

    /// The window or the text lost the focus: edits that wait for a
    /// checkpoint get one now.
    pub(super) fn checkpoint_on_focus_loss(&mut self, cx: &mut Context<Self>) {
        if self.recovery.schedule.is_pending() {
            self.checkpoint(cx);
        }
    }

    /// Writes the text to the store on the background executor.
    fn checkpoint(&mut self, cx: &mut Context<Self>) {
        self.recovery.schedule.clear();
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        let document = self.recovery.document;
        let revision = self.buffer.revision();
        let checkpoint = self.to_checkpoint();
        let write = cx.background_executor().spawn(async move {
            lock(&store).as_mut().map_or(Ok(Outcome::Stale), |store| {
                store.checkpoint(document, revision, checkpoint)
            })
        });
        cx.spawn(async move |this, cx| {
            let outcome = write.await;
            this.update(cx, |editor, cx| {
                editor.checkpointed(document, revision, &outcome, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Shows the result of a checkpoint. While the document's latest edits
    /// are not protected, the warning stays and the checkpoint is tried
    /// again after the quiet delay.
    fn checkpointed(
        &mut self,
        document: DocumentId,
        revision: u64,
        outcome: &io::Result<Outcome>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Err(error) => log::error(
                "cannot write a recovery checkpoint",
                &[("error", Field::Io(error))],
            ),
            Ok(Outcome::Skipped(_)) => {
                log::warning("no recovery checkpoint: the recovery storage is full", &[]);
            }
            Ok(Outcome::Written | Outcome::Stale) => {}
        }
        if document != self.recovery.document {
            return;
        }
        let superseded = self.recovery.saved.is_some_and(|saved| saved >= revision);
        if matches!(outcome, Ok(Outcome::Written)) {
            self.recovery.written += 1;
        }
        self.recovery.warning = match warning_after(
            outcome,
            superseded,
            &self.document_name(),
            self.recovery.cap,
        ) {
            WarningChange::Clear => None,
            WarningChange::Set(warning) => Some(warning),
            WarningChange::Keep => return,
        };
        cx.notify();
        if self.recovery.warning.is_some() && self.is_modified() {
            self.recovery.schedule.edited(Instant::now());
            self.run_checkpoint_timer(cx);
        }
    }

    /// The document was saved at `revision`: its checkpoints go.
    pub(super) fn forget_checkpoints(&mut self, revision: u64, cx: &mut Context<Self>) {
        self.recovery.schedule.clear();
        self.recovery.saved = Some(revision);
        // Without a store, the warning says that recovery is off: it stays.
        if self.recovery.store.is_some() {
            self.recovery.warning = None;
        }
        self.forget_in_background(self.recovery.document, revision, cx);
    }

    /// Another document replaces the shown one, whose unsaved edits are
    /// discarded with their checkpoints.
    pub(super) fn start_recovery_document(&mut self, cx: &mut Context<Self>) {
        self.forget_checkpoints(self.buffer.revision(), cx);
        self.recovery.document = DocumentId(self.recovery.document.0 + 1);
        self.recovery.saved = None;
    }

    /// The document's file is gone, so its text needs a checkpoint. If the
    /// store counts this revision as saved, a checkpoint of it would be
    /// stale: the text becomes a new document, checkpointed at once, and
    /// the old one has nothing to keep, since the save removed its
    /// checkpoints. Otherwise the document keeps its number, so its newest
    /// checkpoint stays until the next one replaces it, and the store can
    /// make room for that one by removing it.
    pub(super) fn protect_deleted(&mut self, cx: &mut Context<Self>) {
        let revision = self.buffer.revision();
        if deleted_needs_new_document(self.recovery.saved, revision) {
            self.start_recovery_document(cx);
            self.checkpoint(cx);
        } else {
            self.schedule_checkpoint(cx);
        }
    }

    fn forget_in_background(&self, document: DocumentId, revision: u64, cx: &Context<Self>) {
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                if let Some(store) = lock(&store).as_mut()
                    && let Err(error) = store.forget(document, revision)
                {
                    eprintln!("pleat: cannot remove a recovery checkpoint: {error}");
                    log::warning(
                        "cannot remove a recovery checkpoint",
                        &[("error", Field::Io(&error))],
                    );
                }
            })
            .detach();
    }

    /// The unsaved edits as the app quits, if there are any and a session can
    /// keep them. The session then stays open when the window goes.
    fn keep_edits(&mut self) -> Option<Kept> {
        // An untitled document without text has nothing to offer.
        let empty = self.target.path().is_none() && self.buffer.text().is_empty();
        if !self.is_modified() || empty {
            return None;
        }
        let store = self.recovery.store.take()?;
        Some(Kept {
            store,
            document: self.recovery.document,
            revision: self.buffer.revision(),
            checkpoint: self.to_checkpoint(),
        })
    }

    fn to_checkpoint(&self) -> Checkpoint {
        Checkpoint {
            path: self.target.path().map(PathBuf::from),
            format: self.target.format(),
            text: self.buffer.text(),
        }
    }

    /// Ends the session cleanly when its window closes: its checkpoints are
    /// not offered at the next launch. The close runs on the background
    /// executor, after a checkpoint being written; [`Sessions`] waits for it
    /// when the app quits.
    pub(super) fn close_recovery_at_the_end(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        if std::mem::replace(&mut self.recovery.closes, true) {
            return;
        }
        cx.default_global::<Sessions>().add(Arc::clone(&store));
        cx.on_release(move |editor, cx| {
            // The app quit with edits in the window.
            if editor.recovery.store.is_none() {
                return;
            }
            cx.background_executor()
                .spawn(async move { close(&store) })
                .detach();
        })
        .detach();
    }

    /// Opens the store of a document that had none until its file is read. It
    /// keeps what it offers.
    pub(super) fn open_recovery(&mut self, cx: &mut Context<Self>) {
        if self.recovery.store.is_some() {
            return;
        }
        self.recovery = Recovery {
            offers: std::mem::take(&mut self.recovery.offers),
            ..Recovery::start(cx)
        };
        self.close_recovery_at_the_end(cx);
    }

    /// Whether a tab whose file was not read yet offers edits of an earlier
    /// session.
    pub(super) fn waits_with_edits(&self) -> bool {
        self.waiting.is_some() && !self.recovery.offers.is_empty()
    }

    /// F9: shows the offered edits in place of the document, which must have
    /// none of its own. The crashed session's checkpoint moves into this
    /// session, so the edits stay protected and take no second copy's space.
    pub(super) fn recover(&mut self, _: &Recover, window: &mut Window, cx: &mut Context<Self>) {
        if self.recovery.offers.is_empty() {
            self.report(strings::NOTHING_TO_RECOVER.to_owned(), cx);
            return;
        }
        if self.has_edits_to_lose() {
            self.report(strings::SAVE_OR_UNDO_BEFORE_RECOVERING.to_owned(), cx);
            return;
        }
        if let Ok(Some(path)) = self.recovery.offers[0].0.path()
            && let Some(place) = Self::open_elsewhere(&path, window, cx)
        {
            // A second buffer of the file could overwrite the first.
            self.report(strings::cannot_recover_open(&path.display(), &place), cx);
            return;
        }
        let (orphan, checkpoint) = match take_offer(&mut self.recovery.offers) {
            Taken::Recovered(orphan, checkpoint) => (orphan, checkpoint),
            Taken::Gone => {
                self.report(strings::EDITS_ARE_GONE.to_owned(), cx);
                return;
            }
            Taken::Failed(error) => {
                log::error("cannot recover the edits", &[("error", Field::Io(&error))]);
                self.report(strings::cannot_recover(&error), cx);
                return;
            }
        };
        self.start_recovery_document(cx);
        let buffer = Buffer::from_text(&checkpoint.text);
        // Never the buffer's revision: the text differs from the file.
        self.saved_revision = u64::MAX;
        self.target.recovered(checkpoint.path, checkpoint.format);
        self.show_buffer(buffer, None, window, cx);
        self.in_step(window, cx);
        let name = self.document_name();
        self.status = strings::recovered(&name).into();
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        let document = self.recovery.document;
        let revision = self.buffer.revision();
        let write = cx.background_executor().spawn(async move {
            let mut guard = lock(&store);
            let Some(store) = guard.as_mut() else {
                return Ok(Outcome::Stale);
            };
            store.adopt(&orphan, document, revision)?;
            Ok(Outcome::Written)
        });
        cx.spawn(async move |this, cx| {
            let outcome = write.await;
            this.update(cx, |editor, cx| {
                editor.checkpointed(document, revision, &outcome, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Shift+F9: drops the offered edits for good.
    pub(super) fn discard_recovery(
        &mut self,
        _: &DiscardRecovery,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recovery.offers.is_empty() {
            self.report(strings::NOTHING_TO_DISCARD.to_owned(), cx);
            return;
        }
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        // Out of the offers while it goes, so a second press does not
        // discard it twice; back if it cannot go.
        let offer = self.recovery.offers.remove(0);
        let orphan = offer.0.clone();
        let discard = cx.background_executor().spawn(async move {
            lock(&store)
                .as_ref()
                .map_or(Ok(()), |store| store.discard(&orphan))
        });
        self.status = strings::DISCARDING.into();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = discard.await;
            this.update(cx, |editor, cx| {
                if result.is_err() {
                    editor.recovery.offers.insert(0, offer);
                }
                editor.status = discard_status(&result).into();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Why edits are not protected, for the status line.
    pub(super) fn recovery_notice(&self) -> Option<String> {
        self.recovery.warning.clone()
    }

    /// The first edits that an earlier session left.
    pub(super) fn recovery_banner(&self) -> Option<Banner> {
        let (_, name) = self.recovery.offers.first()?;
        Some(Banner {
            text: strings::unsaved_edits(name),
            choices: banner::RECOVERY,
        })
    }

    /// Keeps the store busy for `time` from now, as a write to a slow disk
    /// does, for the smoke driver.
    pub fn hold_recovery(&self, time: Duration) {
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        let (sender, held) = mpsc::channel();
        std::thread::spawn(move || {
            let _store = lock(&store);
            sender.send(()).ok();
            std::thread::sleep(time);
        });
        // Until the thread has the store.
        held.recv().ok();
    }

    /// How many checkpoints were written, for the smoke driver.
    pub fn checkpoints_written(&self) -> u64 {
        self.recovery.written
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use pleat_files::recovery::{Checkpoint, DEFAULT_CAP, DocumentId, Orphan, Outcome, Store};

    use super::{
        Kept, Sessions, Shared, Taken, WarningChange, close, deleted_needs_new_document,
        discard_status, lock, take_offer, warning_after,
    };

    #[test]
    fn only_a_saved_text_whose_file_went_becomes_a_new_document() {
        // Saved at 4, file deleted at 4: a checkpoint of 4 would be stale.
        assert!(deleted_needs_new_document(Some(4), 4));
        // Edits since the save, or never saved: the document keeps its
        // number, so its last checkpoint can make room for the next.
        assert!(!deleted_needs_new_document(Some(4), 5));
        assert!(!deleted_needs_new_document(None, 5));
    }

    #[test]
    fn a_skipped_or_failed_checkpoint_warns_until_one_is_written() {
        let skipped = warning_after(
            &Ok(Outcome::Skipped(vec![DocumentId(1)])),
            false,
            "/a.txt",
            2_000_000,
        );
        assert_eq!(
            skipped,
            WarningChange::Set(
                "Warning: the recovery storage is full (2 MB); the latest edits of /a.txt \
                 are not protected"
                    .to_owned()
            )
        );
        let failed = warning_after(
            &Err(io::Error::other("disk full")),
            false,
            "/a.txt",
            2_000_000,
        );
        assert_eq!(
            failed,
            WarningChange::Set(
                "Warning: cannot write a recovery checkpoint: disk full; the latest edits of \
                 /a.txt are not protected"
                    .to_owned()
            )
        );
        // A stale checkpoint changes nothing; a written one ends the warning.
        assert_eq!(
            warning_after(&Ok(Outcome::Stale), false, "/a.txt", 2_000_000),
            WarningChange::Keep
        );
        assert_eq!(
            warning_after(&Ok(Outcome::Written), false, "/a.txt", 2_000_000),
            WarningChange::Clear
        );
        // A checkpoint that a save overtook changes nothing, even failed.
        assert_eq!(
            warning_after(
                &Err(io::Error::other("disk full")),
                true,
                "/a.txt",
                2_000_000
            ),
            WarningChange::Keep
        );
    }

    /// A session in a new folder, and that folder.
    fn session(name: &str) -> io::Result<(Shared, PathBuf)> {
        let root = std::env::temp_dir().join(format!(
            "pleat-editor-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir(&root)?;
        let store = Store::open(&root, DEFAULT_CAP)?;
        Ok((Arc::new(Mutex::new(Some(store))), root))
    }

    /// Whether the session is closed now. Waiting for its lock would hide a
    /// close that still runs.
    fn is_closed(store: &Shared) -> bool {
        store.try_lock().is_ok_and(|store| store.is_none())
    }

    #[test]
    fn quitting_waits_for_a_slow_session_and_closes_every_one() -> io::Result<()> {
        let (slow, slow_root) = session("slow")?;
        let (other, other_root) = session("other")?;
        let mut sessions = Sessions::default();
        sessions.add(Arc::clone(&slow));
        sessions.add(Arc::clone(&other));
        let (sender, held) = mpsc::channel();
        let busy = Arc::clone(&slow);
        let holder = std::thread::spawn(move || {
            let _store = lock(&busy);
            sender.send(()).ok();
            std::thread::sleep(Duration::from_millis(400));
        });
        held.recv().map_err(io::Error::other)?;
        assert!(sessions.end(Vec::new(), Duration::from_secs(60)));
        assert!(is_closed(&slow));
        assert!(is_closed(&other));
        assert!(holder.join().is_ok());
        std::fs::remove_dir_all(slow_root)?;
        std::fs::remove_dir_all(other_root)
    }

    #[test]
    fn quitting_gives_up_on_a_stuck_session_and_closes_the_others() -> io::Result<()> {
        let (stuck, stuck_root) = session("stuck")?;
        let (other, other_root) = session("beside-stuck")?;
        let mut sessions = Sessions::default();
        sessions.add(Arc::clone(&stuck));
        sessions.add(Arc::clone(&other));
        let held = lock(&stuck);
        assert!(!sessions.end(Vec::new(), Duration::from_millis(500)));
        assert!(held.is_some());
        assert!(is_closed(&other));
        drop(held);
        // The thread that waited closes it now; a second close waits for it.
        close(&stuck);
        assert!(lock(&stuck).is_none());
        std::fs::remove_dir_all(stuck_root)?;
        std::fs::remove_dir_all(other_root)
    }

    /// What `store` offers, once that is `count` or after 2 s: a process that
    /// another test starts holds the locks of all sessions for a moment.
    fn offers_of(store: &Store, count: usize) -> io::Result<Vec<Orphan>> {
        for _ in 0..200 {
            let offers = store.orphans()?;
            if offers.len() == count {
                return Ok(offers);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        store.orphans()
    }

    #[test]
    fn quitting_offers_the_kept_edits_and_no_others() -> io::Result<()> {
        let (edited, root) = session("kept")?;
        let checkpoint = |text: &str| Checkpoint {
            path: None,
            format: pleat_files::FileFormat::default(),
            text: text.to_owned(),
        };
        let clean = Arc::new(Mutex::new(Some(Store::open(&root, DEFAULT_CAP)?)));
        for store in [&edited, &clean] {
            let mut store = lock(store);
            let store = store.as_mut().ok_or(io::ErrorKind::NotFound)?;
            store.checkpoint(DocumentId(1), 1, checkpoint("discarded"))?;
            store.checkpoint(DocumentId(2), 1, checkpoint("discarded too"))?;
            store.checkpoint(DocumentId(3), 1, checkpoint("older"))?;
        }
        let mut sessions = Sessions::default();
        sessions.add(Arc::clone(&edited));
        sessions.add(clean);
        let kept = Kept {
            store: edited,
            document: DocumentId(3),
            revision: 2,
            checkpoint: checkpoint("latest"),
        };
        assert!(sessions.end(vec![kept], Duration::from_secs(60)));
        let next = Store::open(&root, DEFAULT_CAP)?;
        let offered: io::Result<Vec<_>> = offers_of(&next, 1)?.iter().map(Orphan::read).collect();
        let offered: Vec<_> = offered?.into_iter().map(|found| found.text).collect();
        assert_eq!(offered, ["latest"]);
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn a_new_window_drops_only_the_closed_sessions() -> io::Result<()> {
        let (closed, closed_root) = session("closed")?;
        let (busy, busy_root) = session("busy")?;
        let (new, new_root) = session("new")?;
        let mut sessions = Sessions::default();
        sessions.add(Arc::clone(&closed));
        sessions.add(Arc::clone(&busy));
        close(&closed);
        let held = lock(&busy);
        sessions.add(Arc::clone(&new));
        drop(held);
        let left: Vec<_> = sessions.0.iter().map(Arc::as_ptr).collect();
        assert_eq!(left, [Arc::as_ptr(&busy), Arc::as_ptr(&new)]);
        assert!(sessions.end(Vec::new(), Duration::from_secs(60)));
        for root in [closed_root, busy_root, new_root] {
            std::fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    #[test]
    fn an_offer_another_launch_took_gives_way_to_the_next() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!(
            "pleat-editor-offers-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir(&root)?;
        for text in ["older", "newer"] {
            let mut crashed = Store::open(&root, DEFAULT_CAP)?;
            let checkpoint = Checkpoint {
                path: None,
                format: pleat_files::FileFormat::default(),
                text: text.to_owned(),
            };
            assert_eq!(
                crashed.checkpoint(DocumentId(1), 1, checkpoint)?,
                Outcome::Written
            );
            // Dropped without closing, as a crash leaves it.
            drop(crashed);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let store = Store::open(&root, DEFAULT_CAP)?;
        let mut offers: Vec<_> = offers_of(&store, 2)?
            .into_iter()
            .map(|orphan| (orphan, String::new()))
            .collect();
        assert_eq!(offers.len(), 2);
        // Another launch discards the first offer.
        let other = Store::open(&root, DEFAULT_CAP)?;
        other.discard(&offers[0].0)?;
        assert!(matches!(take_offer(&mut offers), Taken::Gone));
        assert_eq!(offers.len(), 1);
        match take_offer(&mut offers) {
            Taken::Recovered(_, checkpoint) => assert_eq!(checkpoint.text, "older"),
            taken => panic!("not recovered: {taken:?}"),
        }
        assert_eq!(offers.len(), 0);
        drop((store, other));
        std::fs::remove_dir_all(root)
    }

    #[test]
    fn a_failed_discard_says_the_edits_are_still_offered() {
        assert_eq!(discard_status(&Ok(())), "Discarded the edits");
        assert_eq!(
            discard_status(&Err(io::Error::other("denied"))),
            "Cannot discard the edits: denied; they are still offered"
        );
    }
}
