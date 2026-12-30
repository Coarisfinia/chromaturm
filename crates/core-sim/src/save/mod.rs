//! Deterministic versioned Save/Load pipeline, non-destructive dormant tombstones,
//! and background-thread copy-on-write (COW) autosave (GitHub Issue #11).

mod autosave;
mod codec;
mod codec_events;
mod snapshot;

#[cfg(test)]
mod tests;

use core::fmt;

use lib_crypto::encode_hex_lower;

pub use autosave::{AsyncAutosaveWorker, AutosaveError, AutosaveOutcome, AutosaveReceipt};
pub use codec::{decode_save_bytes, encode_save_bytes, save_sha256_bytes, save_sha256_hex};
pub use snapshot::{DormantTombstone, EntityRegistrySnapshot, SaveGameSnapshot, TypedStoreEntry};

/// Canonical magic header identifying a Chromaturm v1 save file envelope.
pub const SAVE_MAGIC: &[u8; 18] = b"CHROMATURM_SAVE_V1";

/// Current binary save format version stored immediately after [`SAVE_MAGIC`].
pub const SAVE_FORMAT_VERSION: u32 = 1;

/// Fixed envelope header size: 18-byte magic + 4-byte version + 4-byte payload length + 32-byte SHA-256.
pub const SAVE_HEADER_BYTES: usize = 18 + 4 + 4 + 32;

/// Errors returned while capturing, encoding, validating, writing, or restoring a save game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    InvalidMagic,
    UnsupportedVersion { found: u32, expected: u32 },
    ChecksumMismatch { expected: [u8; 32], found: [u8; 32] },
    Truncated,
    TrailingBytes,
    InvalidUtf8,
    InvalidData(&'static str),
    SliceSaveFailed { slice_id: String, message: String },
    SliceLoadFailed { slice_id: String, message: String },
    Io(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "invalid save file magic header"),
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    f,
                    "unsupported save format version {found} (expected {expected})"
                )
            }
            Self::ChecksumMismatch { expected, found } => write!(
                f,
                "save SHA-256 checksum mismatch: expected {}, computed {}",
                encode_hex_lower(expected),
                encode_hex_lower(found)
            ),
            Self::Truncated => write!(f, "unexpected end of save file"),
            Self::TrailingBytes => write!(f, "unexpected trailing bytes after save payload"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string in save payload"),
            Self::InvalidData(msg) => write!(f, "invalid save data: {msg}"),
            Self::SliceSaveFailed { slice_id, message } => {
                write!(f, "slice '{slice_id}' save failed: {message}")
            }
            Self::SliceLoadFailed { slice_id, message } => {
                write!(f, "slice '{slice_id}' load failed: {message}")
            }
            Self::Io(msg) => write!(f, "save I/O error: {msg}"),
        }
    }
}

impl std::error::Error for SaveError {}
