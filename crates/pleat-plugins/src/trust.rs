//! Whether a plugin's file is one that the user trusts (R-025). The check
//! covers the bytes that the host loads later, so nothing can change them in
//! between.

use std::fmt;
use std::str::FromStr;

use minisign_verify::{Error, PublicKey, Signature};
use pleat_strings::plugins as strings;
use sha2::{Digest as _, Sha256};

/// A SHA-256, written as 64 hexadecimal digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest([u8; 32]);

impl Digest {
    /// The digest of a file's bytes.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// The digest of all that `source` gives, read a part at a time.
    pub(crate) fn read(mut source: impl std::io::Read) -> std::io::Result<Self> {
        let mut hash = Sha256::new();
        let mut part = vec![0; 64 * 1024];
        loop {
            match source.read(&mut part) {
                Ok(0) => return Ok(Self(hash.finalize().into())),
                Ok(length) => hash.update(&part[..length]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

/// The text is no SHA-256 or no minisign public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseError(&'static str);

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&strings::this_is_not(&self.0))
    }
}

impl std::error::Error for ParseError {}

impl FromStr for Digest {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        let error = ParseError(strings::DIGEST);
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return Err(error);
        };
        let pairs: &[[u8; 2]; 32] = pairs.try_into().map_err(|_| error)?;
        let mut digest = [0; 32];
        for (byte, pair) in digest.iter_mut().zip(pairs) {
            for &digit in pair {
                let value = char::from(digit).to_digit(16).ok_or(error)?;
                *byte = *byte << 4 | u8::try_from(value).map_err(|_| error)?;
            }
        }
        Ok(Self(digest))
    }
}

/// The key of a publisher that the user trusts: the second line of a
/// `minisign.pub` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publisher(PublicKey);

impl FromStr for Publisher {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, ParseError> {
        PublicKey::from_base64(text)
            .map(Self)
            .map_err(|_| ParseError(strings::PUBLISHER))
    }
}

/// What makes a plugin's file trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Its SHA-256 is the one recorded when the user installed it. That
    /// proves that the file did not change, not who made it.
    Digest,
    /// One of these publishers signed it.
    Signed(Vec<Publisher>),
}

/// Why a plugin's file is not trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distrust {
    /// No SHA-256 is recorded for the plugin.
    NoDigest,
    /// The file is not the one whose SHA-256 is recorded.
    Modified,
    /// There is no signature next to the file.
    NoSignature,
    /// The signature is not in minisign's format, or of a kind that Pleat
    /// does not accept.
    MalformedSignature,
    /// No configured publisher has the key that made the signature.
    UnknownPublisher,
    /// The signature is not one of this file by that publisher.
    WrongSignature,
    /// It is a native plugin, and the user did not trust it as one.
    Native,
}

impl fmt::Display for Distrust {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoDigest => strings::NO_DIGEST,
            Self::Modified => strings::MODIFIED,
            Self::NoSignature => strings::NO_SIGNATURE,
            Self::MalformedSignature => strings::MALFORMED_SIGNATURE,
            Self::UnknownPublisher => strings::UNKNOWN_PUBLISHER,
            Self::WrongSignature => strings::WRONG_SIGNATURE,
            Self::Native => strings::NATIVE,
        })
    }
}

impl Policy {
    /// Checks a plugin's file, with the digest recorded for the plugin and
    /// the content of the file's `.minisig`.
    pub(crate) fn check(
        &self,
        file: &[u8],
        recorded: Option<Digest>,
        signature: Option<&[u8]>,
    ) -> Result<(), Distrust> {
        match self {
            Self::Digest => match recorded {
                None => Err(Distrust::NoDigest),
                Some(recorded) if recorded == Digest::of(file) => Ok(()),
                Some(_) => Err(Distrust::Modified),
            },
            Self::Signed(publishers) => {
                let signature = signature.ok_or(Distrust::NoSignature)?;
                check_signature(file, signature, publishers)
            }
        }
    }
}

/// The additional check of a native plugin, under either policy: the user
/// trusted this plugin, with this SHA-256, to run outside the sandbox.
pub fn check_native(file: &[u8], trusted: bool, recorded: Option<Digest>) -> Result<(), Distrust> {
    if !trusted {
        return Err(Distrust::Native);
    }
    Policy::Digest.check(file, recorded, None)
}

fn check_signature(
    file: &[u8],
    signature: &[u8],
    publishers: &[Publisher],
) -> Result<(), Distrust> {
    let text = std::str::from_utf8(signature).map_err(|_| Distrust::MalformedSignature)?;
    let signature = Signature::decode(text).map_err(|_| Distrust::MalformedSignature)?;
    let mut reason = Distrust::UnknownPublisher;
    for Publisher(key) in publishers {
        // Not the older signatures of the file itself: minisign signs
        // its hash by default.
        match key.verify(file, &signature, false) {
            Ok(()) => return Ok(()),
            Err(Error::UnexpectedKeyId) => {}
            Err(Error::UnexpectedAlgorithm) => reason = Distrust::MalformedSignature,
            Err(_) => reason = Distrust::WrongSignature,
        }
    }
    Err(reason)
}

#[cfg(test)]
mod tests;
