use std::fmt;

use crate::{MAX_ERROR_LENGTH, strings};

/// The error statuses of the ABI (section 4). Their numbers are the values
/// that cross the boundary; 0 is success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    /// A value breaks a rule of the ABI.
    InvalidArgument = -1,
    /// A wrong magic number.
    BadMagic = -2,
    /// Another ABI version in a record's header.
    BadVersion = -3,
    /// A record's size is too small or not the length of its buffer.
    BadSize = -4,
    /// An offset or length points outside its record, file or memory.
    BadLength = -5,
    /// Text that is not UTF-8.
    InvalidUtf8 = -6,
    /// The handle was never valid or is no longer valid.
    StaleHandle = -7,
    /// The plugin lacks the capability.
    Denied = -8,
    /// No such command, service, setting, event or result.
    NotFound = -9,
    /// Another ABI, API or service version, or another kind of file.
    Incompatible = -10,
    /// The caller's buffer is too small.
    BufferTooSmall = -11,
    /// The call was cancelled.
    Cancelled = -12,
    /// The document has a newer revision.
    StaleRevision = -13,
    /// A length, count, depth or resource is over its limit.
    LimitExceeded = -14,
    /// The call would reenter a running plugin.
    Reentrant = -15,
    /// The kind or extension point does not exist in this API version.
    Unsupported = -16,
    /// The JSON breaks the rules of the ABI or its schema.
    BadJson = -17,
    /// A plugin failed.
    PluginFailed = -18,
    /// An error of the host that the caller did not cause.
    Internal = -19,
}

impl Status {
    /// The value that crosses the boundary.
    #[must_use]
    pub const fn code(self) -> i32 {
        self as i32
    }

    /// The status with that value; `None` for 0 and for one that this
    /// version of the ABI does not know.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            -1 => Self::InvalidArgument,
            -2 => Self::BadMagic,
            -3 => Self::BadVersion,
            -4 => Self::BadSize,
            -5 => Self::BadLength,
            -6 => Self::InvalidUtf8,
            -7 => Self::StaleHandle,
            -8 => Self::Denied,
            -9 => Self::NotFound,
            -10 => Self::Incompatible,
            -11 => Self::BufferTooSmall,
            -12 => Self::Cancelled,
            -13 => Self::StaleRevision,
            -14 => Self::LimitExceeded,
            -15 => Self::Reentrant,
            -16 => Self::Unsupported,
            -17 => Self::BadJson,
            -18 => Self::PluginFailed,
            -19 => Self::Internal,
            _ => return None,
        })
    }
}

/// Why a plugin's file, record or message is refused: a status for the
/// plugin and an English reason for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    status: Status,
    reason: String,
}

impl Refusal {
    /// The reason can quote what the plugin sent, so it is cut to the limit
    /// of an error message.
    #[must_use]
    pub fn new(status: Status, mut reason: String) -> Self {
        reason.truncate(reason.floor_char_boundary(MAX_ERROR_LENGTH));
        Self { status, reason }
    }

    /// The same refusal for item `index` of a batch.
    #[must_use]
    pub fn in_item(self, index: usize) -> Self {
        Self::new(self.status, strings::item(&index, &self.reason))
    }

    /// The ABI's status for it.
    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for Refusal {}
