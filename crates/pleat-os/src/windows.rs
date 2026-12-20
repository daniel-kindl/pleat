//! Windows: `QueryPerformanceCounter` and `SendInput`.

use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_X,
};

pub fn mono_now_ns() -> Option<u64> {
    let mut ticks = 0;
    #[allow(unsafe_code)]
    // SAFETY: `ticks` is a valid, writable i64 for the whole call.
    let counted = unsafe { QueryPerformanceCounter(&raw mut ticks) } != 0;
    let mut frequency = 0;
    #[allow(unsafe_code)]
    // SAFETY: `frequency` is a valid, writable i64 for the whole call.
    let known = unsafe { QueryPerformanceFrequency(&raw mut frequency) } != 0;
    if !counted || !known || frequency <= 0 || ticks < 0 {
        return None;
    }
    let nanos = i128::from(ticks) * 1_000_000_000 / i128::from(frequency);
    u64::try_from(nanos).ok()
}

pub struct Injector;

impl Injector {
    #[allow(clippy::unnecessary_wraps)]
    pub fn new() -> Result<Self, String> {
        Ok(Self)
    }

    #[allow(clippy::unused_self)]
    pub fn type_key(&mut self) -> Result<u64, String> {
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        let size =
            i32::try_from(std::mem::size_of::<INPUT>()).map_err(|error| error.to_string())?;
        let count = u32::try_from(inputs.len()).map_err(|error| error.to_string())?;
        let input = mono_now_ns().ok_or("the performance counter cannot be read")?;
        #[allow(unsafe_code)]
        // SAFETY: `inputs` holds `count` valid INPUT values of `size` bytes
        // and outlives the call.
        let sent = unsafe { SendInput(count, inputs.as_ptr(), size) };
        if sent != count {
            if sent == 1 {
                // Only the press went through: release X, or it stays down.
                let release = [key(KEYEVENTF_KEYUP)];
                #[allow(unsafe_code)]
                // SAFETY: `release` holds one valid INPUT value of `size`
                // bytes and outlives the call.
                let _ = unsafe { SendInput(1, release.as_ptr(), size) };
            }
            return Err(format!(
                "SendInput took {sent} of {count} events: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(input)
    }
}

fn key(flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_X,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
