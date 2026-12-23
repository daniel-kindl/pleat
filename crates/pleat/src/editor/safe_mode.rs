//! Whether plugins run in this process (plan increment 10d, spec R-022): not
//! in safe mode, and not while Pleat offers it after two failed starts.

use gpui::{App, Global};

/// The same in all windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Plugins {
    #[default]
    On,
    /// Off until the user chooses.
    Offered,
    /// Safe mode.
    Off,
}

impl Global for Plugins {}

impl Plugins {
    /// Before any window opens.
    pub const fn at_start(safe_mode: bool, offers_safe_mode: bool) -> Self {
        if safe_mode {
            Self::Off
        } else if offers_safe_mode {
            Self::Offered
        } else {
            Self::On
        }
    }

    pub fn now(cx: &App) -> Self {
        cx.try_global().copied().unwrap_or_default()
    }

    /// What every window shows as long as it is so.
    pub fn notice(self) -> Option<String> {
        let notice = match self {
            Self::On => return None,
            Self::Offered => {
                "Pleat failed to start twice, so plugins are off. \
                 F7: use safe mode, Shift+F7: turn plugins on"
            }
            Self::Off => "Safe mode: plugins are off",
        };
        Some(notice.to_owned())
    }
}

/// Answers the offer, if there is one.
pub fn choose(plugins: Plugins, cx: &mut App) {
    if Plugins::now(cx) == Plugins::Offered {
        cx.set_global(plugins);
        cx.refresh_windows();
    }
}
