//! Recovery checkpoints in the editor (plan increment 8d, spec R-009): when
//! to write them, the warning while edits are not protected, and the offer
//! to recover the edits a crashed session left.
//!
//! The store is [`pleat_files::recovery`]. Checkpoints are written on the
//! background executor, so a large document never stalls typing.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use gpui::{App, Context, Window};
use pleat_files::recovery::{
    Checkpoint, DEFAULT_CAP, DocumentId, Orphan, Outcome, Schedule, Store,
};
use pleat_kernel::Buffer;

use super::{DiscardRecovery, Editor, Recover};

/// Names the store's folder in place of `data/recovery` in the installation
/// directory, for the smoke suite and the benchmark harness, whose runs must
/// not see each other's checkpoints.
const DIRECTORY_ENV: &str = "PLEAT_RECOVERY_DIR";

/// The store, shared with the background writes. None once the session is
/// closed.
type Shared = Arc<Mutex<Option<Store>>>;

/// The recovery state of the editor's document.
pub struct Recovery {
    store: Option<Shared>,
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
}

impl Recovery {
    /// Opens this installation's store and finds what crashed sessions left.
    /// Without a store, editing works and a warning says that recovery is
    /// off (spec R-001: a read-only installation).
    pub fn start() -> Self {
        Self::open(true)
    }

    /// As [`Self::start`] for a further window of this process: the first
    /// one offers what crashed sessions left.
    pub fn start_without_offers() -> Self {
        Self::open(false)
    }

    fn open(with_offers: bool) -> Self {
        let root = match store_root() {
            Ok(root) => root,
            Err(error) => return Self::off(format!("Recovery is off: {error}")),
        };
        match Store::open(&root, DEFAULT_CAP) {
            Ok(store) => {
                let orphans = if with_offers {
                    store.orphans().unwrap_or_else(|error| {
                        eprintln!("pleat: cannot read the recovery checkpoints: {error}");
                        Vec::new()
                    })
                } else {
                    Vec::new()
                };
                let offers = orphans
                    .into_iter()
                    .map(|orphan| {
                        let name = match orphan.path() {
                            Ok(Some(path)) => path.display().to_string(),
                            Ok(None) => "an untitled document".to_owned(),
                            Err(_) => "a document".to_owned(),
                        };
                        (orphan, name)
                    })
                    .collect();
                Self {
                    store: Some(Arc::new(Mutex::new(Some(store)))),
                    offers,
                    ..Self::off(String::new())
                }
            }
            Err(error) => Self::off(format!(
                "Recovery is off: cannot use {}: {error}",
                root.display()
            )),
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
            document: DocumentId(1),
            schedule: Schedule::default(),
            timer_running: false,
            warning: (!warning.is_empty()).then_some(warning),
            offers: Vec::new(),
            written: 0,
            saved: None,
        }
    }
}

/// `data/recovery` in the installation directory (spec R-001 and D-004),
/// unless [`DIRECTORY_ENV`] names another folder.
fn store_root() -> io::Result<PathBuf> {
    if let Some(folder) = std::env::var_os(DIRECTORY_ENV) {
        if folder.is_empty() {
            // Not the working folder: a store there would be written anywhere.
            return Err(io::Error::other(format!("{DIRECTORY_ENV} is empty")));
        }
        return Ok(PathBuf::from(folder));
    }
    let program = std::env::current_exe()?;
    let installation = program
        .parent()
        .ok_or_else(|| io::Error::other("the program's folder is unknown"))?;
    Ok(installation.join("data").join("recovery"))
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

fn warning_after(outcome: &io::Result<Outcome>, superseded: bool, name: &str) -> WarningChange {
    if superseded {
        return WarningChange::Keep;
    }
    let reason = match outcome {
        Ok(Outcome::Written) => return WarningChange::Clear,
        Ok(Outcome::Stale) => return WarningChange::Keep,
        Ok(Outcome::Skipped(_)) => format!(
            "the recovery storage is full ({} MB)",
            DEFAULT_CAP / 1024 / 1024
        ),
        Err(error) => format!("cannot write a recovery checkpoint: {error}"),
    };
    WarningChange::Set(format!(
        "Warning: {reason}; the latest edits of {name} are not protected"
    ))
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
        Ok(()) => "Discarded the edits".to_owned(),
        Err(error) => format!("Cannot discard the edits: {error}; they are still offered"),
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
        let checkpoint = Checkpoint {
            path: self.target.path().map(PathBuf::from),
            format: self.target.format(),
            text: self.buffer.text(),
        };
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
        if document != self.recovery.document {
            return;
        }
        let superseded = self.recovery.saved.is_some_and(|saved| saved >= revision);
        if matches!(outcome, Ok(Outcome::Written)) {
            self.recovery.written += 1;
        }
        self.recovery.warning = match warning_after(outcome, superseded, &self.document_name()) {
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
                }
            })
            .detach();
    }

    /// Ends the session cleanly when its window closes or the app quits: its
    /// checkpoints are not offered at the next launch. The quit hook is the
    /// app's, not the editor's, so it runs even after the window and the
    /// editor are gone, and waits for a close that the window started. The
    /// close runs on the background executor, after a checkpoint being
    /// written; GPUI waits for it up to its shutdown timeout. A close cut
    /// short leaves the session looking crashed: its edits are offered, not
    /// lost.
    pub(super) fn close_recovery_at_the_end(&self, cx: &Context<Self>) {
        let Some(store) = self.recovery.store.clone() else {
            return;
        };
        let released = Arc::clone(&store);
        cx.on_release(move |_, cx| {
            cx.background_executor()
                .spawn(async move { close(&released) })
                .detach();
        })
        .detach();
        // The app's hook: `cx.on_app_quit` would end with the editor.
        App::on_app_quit(cx, move |cx| {
            let store = Arc::clone(&store);
            cx.background_executor().spawn(async move { close(&store) })
        })
        .detach();
    }

    /// F9: shows the offered edits in place of the document, which must have
    /// none of its own. The crashed session's checkpoint moves into this
    /// session, so the edits stay protected and take no second copy's space.
    pub(super) fn recover(&mut self, _: &Recover, window: &mut Window, cx: &mut Context<Self>) {
        if self.recovery.offers.is_empty() {
            self.report(
                "F9 recovers edits after a crash: there are none".to_owned(),
                cx,
            );
            return;
        }
        if self.has_edits_to_lose() {
            self.report("Save or undo the edits before recovering".to_owned(), cx);
            return;
        }
        if let Ok(Some(path)) = self.recovery.offers[0].0.path()
            && Self::other_window_showing(&path, window, cx).is_some()
        {
            // A second buffer of the file could overwrite the first.
            self.report(
                format!(
                    "Cannot recover: {} is open in another window. Close it first",
                    path.display()
                ),
                cx,
            );
            return;
        }
        let (orphan, checkpoint) = match take_offer(&mut self.recovery.offers) {
            Taken::Recovered(orphan, checkpoint) => (orphan, checkpoint),
            Taken::Gone => {
                self.report(
                    "The edits are gone: another Pleat recovered or discarded them".to_owned(),
                    cx,
                );
                return;
            }
            Taken::Failed(error) => {
                self.report(format!("Cannot recover the edits: {error}"), cx);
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
        self.status = format!("Recovered the edits of {name}: save to keep them").into();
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
            self.report(
                "Shift+F9 discards edits after a crash: there are none".to_owned(),
                cx,
            );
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
        self.status = "Discarding the edits".into();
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

    /// The warning and the recovery offer for the status line, if any.
    pub(super) fn recovery_notice(&self) -> Option<String> {
        let offer = self.recovery.offers.first().map(|(_, name)| {
            format!("Unsaved edits of {name} from a crash: F9 recover, Shift+F9 discard")
        });
        match (&self.recovery.warning, offer) {
            (Some(warning), Some(offer)) => Some(format!("{warning}  ·  {offer}")),
            (Some(warning), None) => Some(warning.clone()),
            (None, offer) => offer,
        }
    }

    /// How many checkpoints were written, for the smoke driver.
    pub fn checkpoints_written(&self) -> u64 {
        self.recovery.written
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use pleat_files::recovery::{DocumentId, Outcome};

    use super::{
        Taken, WarningChange, deleted_needs_new_document, discard_status, take_offer, warning_after,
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
        let skipped = warning_after(&Ok(Outcome::Skipped(vec![DocumentId(1)])), false, "/a.txt");
        assert_eq!(
            skipped,
            WarningChange::Set(
                "Warning: the recovery storage is full (256 MB); the latest edits of /a.txt \
                 are not protected"
                    .to_owned()
            )
        );
        let failed = warning_after(&Err(io::Error::other("disk full")), false, "/a.txt");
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
            warning_after(&Ok(Outcome::Stale), false, "/a.txt"),
            WarningChange::Keep
        );
        assert_eq!(
            warning_after(&Ok(Outcome::Written), false, "/a.txt"),
            WarningChange::Clear
        );
        // A checkpoint that a save overtook changes nothing, even failed.
        assert_eq!(
            warning_after(&Err(io::Error::other("disk full")), true, "/a.txt"),
            WarningChange::Keep
        );
    }

    #[test]
    fn an_offer_another_launch_took_gives_way_to_the_next() -> io::Result<()> {
        use pleat_files::recovery::{Checkpoint, DEFAULT_CAP, Store};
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
        let mut offers = Vec::new();
        for _ in 0..200 {
            offers = store.orphans()?;
            if offers.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut offers: Vec<_> = offers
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
