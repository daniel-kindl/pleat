//! The functions of a plugin that the host calls, and the manifest in its
//! file (`docs/abi/v1.md`, sections 7.12, 8.4 and 12).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;

use pleat_plugin_api::{
    Command, Edit, Highlight, HighlightRequest, Record, Replacement, Transform, invoke, read_items,
    write_batch,
};

use crate::message::write_parts;
use crate::strings;
use crate::{
    Action, Error, Event, FinishedJob, Host, Job, Outline, Plugin, Render, ServiceCall, Status,
    WorkspaceCall,
};

/// Exports a plugin: its type, which implements [`Plugin`], and the JSON of
/// its manifest as a constant string. The manifest names the kind that the
/// crate is built as, `wasm` or `native`. Use it once in a crate.
#[macro_export]
macro_rules! plugin {
    ($plugin:ty, $manifest:expr $(,)?) => {
        const _: () = {
            // Not a name that `$manifest` may use: an item is not hygienic.
            const __PLEAT_MANIFEST: &str = $manifest;

            #[used]
            #[cfg_attr(target_family = "wasm", unsafe(link_section = "pleat.manifest.v1"))]
            #[cfg_attr(not(target_family = "wasm"), unsafe(link_section = ".pleatmd"))]
            static BLOB: [u8; $crate::private::blob_size(__PLEAT_MANIFEST)] =
                $crate::private::blob(__PLEAT_MANIFEST);

            static PLUGIN: $crate::private::Slot<$plugin> = $crate::private::Slot::new();

            #[cfg_attr(target_family = "wasm", unsafe(export_name = "pleat_activate"))]
            extern "C" fn activate(call: u64) -> i32 {
                PLUGIN.activate(call)
            }

            #[cfg_attr(target_family = "wasm", unsafe(export_name = "pleat_deactivate"))]
            extern "C" fn deactivate(call: u64) -> i32 {
                PLUGIN.deactivate(call)
            }

            #[cfg_attr(target_family = "wasm", unsafe(export_name = "pleat_invoke"))]
            extern "C" fn invoke(call: u64, kind: u32, length: u32) -> i32 {
                PLUGIN.invoke(call, kind, length)
            }

            #[cfg(not(target_family = "wasm"))]
            #[unsafe(no_mangle)]
            unsafe extern "C" fn pleat_plugin_v1_entry(
                host: *const $crate::private::HostTable,
                plugin: *mut *const $crate::private::PluginTable,
            ) -> i32 {
                static TABLE: $crate::private::PluginTable =
                    $crate::private::PluginTable::new(activate, deactivate, invoke);
                // SAFETY: the host calls this with its table and a place for
                // the plugin's.
                unsafe { $crate::private::enter(host, plugin, &TABLE) }
            }
        };
    };
}

/// The plugin while it is active.
pub struct Slot<P>(Mutex<Option<P>>);

impl<P: Plugin> Slot<P> {
    /// Nothing is active yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// The function `activate`.
    pub fn activate(&self, call: u64) -> i32 {
        // The host may start a library again whose last run failed.
        self.0.clear_poison();
        self.run(call, |slot, host| {
            // The last run may have left its plugin here.
            drop(slot.take());
            *slot = Some(P::activate(host)?);
            Ok(())
        })
    }

    /// The function `deactivate`.
    pub fn deactivate(&self, call: u64) -> i32 {
        self.run(call, |slot, host| active(slot.take())?.deactivate(host))
    }

    /// The function `invoke`.
    pub fn invoke(&self, call: u64, kind: u32, length: u32) -> i32 {
        self.run(call, |slot, host| {
            let plugin = active(slot.as_mut())?;
            let input = host.input(length)?;
            match kind {
                invoke::COMMAND => plugin.command(host, &Command::read(&input)?),
                invoke::EVENT => {
                    let event = Event::read(&input)?;
                    match FinishedJob::of(&event)? {
                        Some(job) => plugin.job_finished(host, &job),
                        None => plugin.event(host, &event),
                    }
                }
                invoke::JOB => {
                    let answer = plugin.job(host, &Job::read(&input)?)?;
                    host.output(answer.as_bytes())
                }
                invoke::SERVICE => {
                    let answer = plugin.service(host, &ServiceCall::read(&input)?)?;
                    host.output(answer.as_bytes())
                }
                invoke::HIGHLIGHT => host.output(&highlight(plugin, host, &input)?),
                invoke::TRANSFORM => host.output(&transform(plugin, host, &input)?),
                invoke::RENDER => {
                    let render = Render::read(&input)?;
                    let root = plugin.render(host, &render)?;
                    host.output(&root.write(render.surface, render.document))
                }
                invoke::OUTLINE => {
                    let parts = plugin.outline(host, &Outline::read(&input)?)?;
                    host.output(write_parts(&parts).as_bytes())
                }
                invoke::WORKSPACE => {
                    let answer = plugin.workspace(host, &WorkspaceCall::read(&input)?)?;
                    host.output(answer.write().as_bytes())
                }
                invoke::ACTION => plugin.action(host, &Action::read(&input)?),
                _ => Err(Error::new(
                    Status::Unsupported,
                    strings::unknown_invocation(&kind),
                )),
            }
        })
    }

    /// Runs `body` for the host's call and returns its status. A panic stays
    /// here. It fails this call and the next ones, because it may have left
    /// the plugin half changed.
    fn run(&self, call: u64, body: impl FnOnce(&mut Option<P>, &Host) -> Result<(), Error>) -> i32 {
        let host = Host::new(call);
        let result = catch_unwind(AssertUnwindSafe(|| {
            // A panic leaves the lock poisoned. A trap of a WASM module
            // leaves it locked, since nothing ran after it.
            let mut slot = self.0.try_lock().map_err(|_| failed(strings::ENDED))?;
            body(&mut slot, &host)
        }));
        let result = result.unwrap_or_else(|panic| {
            let message = panic
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
            let error = failed(&strings::panicked(&message.unwrap_or(strings::NO_MESSAGE)));
            // Dropping it runs code of the plugin too, which may panic again.
            if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
                std::mem::forget(again);
            }
            Err(error)
        });
        match result {
            Ok(()) => 0,
            Err(error) => {
                host.fail(&error);
                error.status().code()
            }
        }
    }
}

impl<P: Plugin> Default for Slot<P> {
    fn default() -> Self {
        Self::new()
    }
}

/// The answer to one request to highlight, or to a batch of them.
fn highlight<P: Plugin>(plugin: &mut P, host: &Host, input: &[u8]) -> Result<Vec<u8>, Error> {
    let requests = read_items::<HighlightRequest>(input)?;
    let mut answers = Vec::with_capacity(requests.items.len());
    for request in &requests.items {
        let highlight = Highlight {
            document: request.document,
            revision: request.revision,
            spans: plugin.highlight(host, request)?,
        };
        answers.push(highlight.write());
    }
    Ok(if requests.batch {
        write_batch(Highlight::MAGIC, &answers)
    } else {
        answers.concat()
    })
}

/// The edit that a transform answers with.
fn transform<P: Plugin>(plugin: &mut P, host: &Host, input: &[u8]) -> Result<Vec<u8>, Error> {
    let input = Transform::read(input)?;
    let changes = plugin.transform(host, &input)?;
    let mut replacements: Vec<Replacement> = changes
        .iter()
        .map(|change| Replacement {
            start: change.start,
            end: change.end,
            text: &change.text,
        })
        .collect();
    if replacements.is_empty() {
        // An edit has at least one, and one of nothing changes nothing.
        replacements.push(Replacement {
            start: input.start,
            end: input.start,
            text: "",
        });
    }
    let edit = Edit {
        document: input.document,
        base_revision: input.revision,
        replacements,
    };
    Ok(edit.write())
}

fn active<T>(plugin: Option<T>) -> Result<T, Error> {
    plugin.ok_or_else(|| failed(strings::NOT_ACTIVE))
}

fn failed(reason: &str) -> Error {
    Error::new(Status::PluginFailed, reason.to_owned())
}

/// The bytes before the JSON of a manifest blob.
const BLOB_HEADER_SIZE: usize = 24;

/// The size of the manifest blob that holds `json`.
#[must_use]
pub const fn blob_size(json: &str) -> usize {
    BLOB_HEADER_SIZE + json.len()
}

/// The manifest blob that holds `json`.
///
/// # Panics
///
/// If `N` is not its size, or more than the host takes. This fails the build
/// of the plugin.
#[must_use]
pub const fn blob<const N: usize>(json: &str) -> [u8; N] {
    assert!(N == blob_size(json));
    assert!(N <= 65_536, "the manifest is too large");
    let json = json.as_bytes();
    let mut blob = [0; N];
    // A blob has at most 65,536 bytes.
    #[allow(clippy::cast_possible_truncation)]
    let [size, length] = [(N as u32).to_le_bytes(), (json.len() as u32).to_le_bytes()];
    // The header of a record, and the span of the JSON.
    let words = [*b"PLMD", [1, 0, 0, 0], size, [0; 4], [24, 0, 0, 0], length];
    let mut at = 0;
    while at < N {
        blob[at] = if at < BLOB_HEADER_SIZE {
            words[at / 4][at % 4]
        } else {
            json[at - BLOB_HEADER_SIZE]
        };
        at += 1;
    }
    blob
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use pleat_plugin_api::HighlightSpan;

    use super::*;
    use crate::{ActionKind, PartPlace, Reason, WorkspaceAction};

    /// Panics when it is dropped.
    struct Bomb;

    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("dropped");
        }
    }

    impl Plugin for Bomb {
        fn activate(_: &Host) -> Result<Self, Error> {
            std::panic::panic_any(Bomb)
        }

        fn command(&mut self, _: &Host, _: &Command) -> Result<(), Error> {
            Ok(())
        }
    }

    /// Past `run` is the C boundary, where a panic would end Pleat.
    #[test]
    fn a_panic_whose_value_panics_when_dropped_stays_inside() {
        let slot = Slot::<Bomb>::new();
        for _ in 0..2 {
            assert_eq!(slot.activate(0), Status::PluginFailed.code());
        }
    }

    /// Has the one span that it was asked for.
    struct Whole;

    impl Plugin for Whole {
        fn activate(_: &Host) -> Result<Self, Error> {
            Ok(Self)
        }

        fn highlight(
            &mut self,
            _: &Host,
            request: &HighlightRequest,
        ) -> Result<Vec<HighlightSpan>, Error> {
            Ok(vec![HighlightSpan {
                start: request.start,
                end: request.end,
                style: 0,
            }])
        }
    }

    fn request(document: u64) -> HighlightRequest<'static> {
        HighlightRequest {
            document,
            revision: document + 1,
            start: document + 2,
            end: document + 5,
            highlighter: "example.whole.all",
            language: "c",
        }
    }

    /// Pleat asks for one part at a time, so only this sends a batch.
    #[test]
    fn a_batch_of_requests_to_highlight_gets_a_batch_of_answers() {
        for (batch, documents) in [(true, vec![7, 3]), (true, vec![7]), (false, vec![7])] {
            let requests: Vec<_> = documents.iter().map(|&d| request(d).write()).collect();
            let input = if batch {
                write_batch(HighlightRequest::MAGIC, &requests)
            } else {
                requests.concat()
            };
            let output = highlight(&mut Whole, &Host::new(0), &input);
            let output = output.unwrap_or_else(|error| panic!("{error}"));
            let answers =
                read_items::<Highlight>(&output).unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(answers.batch, batch);
            let answers: Vec<_> = answers
                .items
                .iter()
                .map(|answer| {
                    (
                        answer.document,
                        answer.revision,
                        answer.spans[0].start,
                        answer.spans[0].end,
                    )
                })
                .collect();
            let expected: Vec<_> = documents
                .iter()
                .map(|d| (*d, d + 1, d + 2, d + 5))
                .collect();
            assert_eq!(answers, expected);
        }
    }

    /// Has only what it must have.
    struct Bare;

    impl Plugin for Bare {
        fn activate(_: &Host) -> Result<Self, Error> {
            Ok(Self)
        }
    }

    #[test]
    fn what_a_plugin_does_not_answer_is_unsupported() {
        let (host, some) = (&Host::new(0), String::new);
        let command = Command {
            document: 1,
            revision: 1,
            anchor: 0,
            head: 0,
            command: "example.bare.run",
            arguments: "",
        };
        let text = Transform {
            document: 1,
            revision: 1,
            start: 0,
            transform: "example.bare.none",
            text: "a",
        };
        let render = Render {
            surface: 1,
            reason: Reason::Open,
            width: 1,
            height: 1,
            document: None,
            view: None,
        };
        let call = ServiceCall {
            service: some(),
            method: some(),
            params: some(),
            caller: some(),
        };
        let event = Event {
            name: some(),
            payload: some(),
            source: some(),
        };
        let job = Job {
            job: 1,
            name: some(),
            params: some(),
        };
        let outline = Outline {
            surface: 1,
            document: 1,
            revision: 1,
            renderer: some(),
            language: some(),
            start: PartPlace {
                offset: 0,
                state: None,
            },
            bytes: 1,
            lines: 1,
            ends: Vec::new(),
        };
        let workspaces = WorkspaceCall {
            provider: some(),
            action: WorkspaceAction::List,
        };
        let action = Action {
            surface: 1,
            kind: ActionKind::Press,
            action: 1,
            texts: BTreeMap::new(),
            document: None,
        };
        let answers = [
            ("buttons", Bare.action(host, &action)),
            ("commands", Bare.command(host, &command)),
            ("highlighters", Bare.highlight(host, &request(1)).map(drop)),
            ("transforms", Bare.transform(host, &text).map(drop)),
            ("panels", Bare.render(host, &render).map(drop)),
            (
                "parts of a document",
                Bare.outline(host, &outline).map(drop),
            ),
            ("services", Bare.service(host, &call).map(drop)),
            ("events", Bare.event(host, &event)),
            ("jobs", Bare.job(host, &job).map(drop)),
            ("workspaces", Bare.workspace(host, &workspaces).map(drop)),
        ];
        for (what, answer) in answers {
            let message = format!("the plugin has no {what}");
            assert_eq!(answer, Err(Error::new(Status::Unsupported, message)));
        }
    }
}
