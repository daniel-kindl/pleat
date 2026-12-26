//! Work on the text beside the thread of the windows (plan increment 12j,
//! spec R-036).

use gpui::{App, Context, Global, Task};
use pleat_kernel::RopeStorage;
use pleat_workers::{Cancel, Workers, default_threads};

use super::Editor;

/// The pool that all windows share. Its threads start with the first work.
struct Pool(Workers);

impl Global for Pool {}

impl Default for Pool {
    fn default() -> Self {
        Self(Workers::new(default_threads()))
    }
}

/// The pool for what is slow on a processor. Work that waits for something
/// else would keep its threads from that.
pub(super) fn pool(cx: &mut App) -> &Workers {
    &cx.default_global::<Pool>().0
}

impl Editor {
    /// Runs `work` for the text as it is now and gives its result to `show`,
    /// unless the view shows another text by then. To drop the task cancels
    /// the work.
    #[must_use = "to drop the task cancels the work"]
    pub fn compute<T: Send + 'static>(
        &self,
        work: impl FnOnce(&RopeStorage, &Cancel) -> T + Send + 'static,
        show: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let key = self.content_key();
        let text = self.buffer.storage().clone();
        let job = pool(cx).spawn(move |cancel| work(&text, cancel));
        cx.spawn(async move |editor, cx| {
            let Some(result) = job.result().await else {
                return;
            };
            editor
                .update(cx, |editor, cx| {
                    if editor.content_key() == key {
                        show(editor, result, cx);
                    }
                })
                .ok();
        })
    }
}
