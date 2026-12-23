//! The envelope around pipeline cache files: an identity the device must
//! match and a hash over everything, checked before the driver sees a byte.
//! The hash has no key, so it finds damage but not forgery. Pure, so it can
//! be unit tested.
//!
//! Layout, little-endian: magic (8), vendor ID (4), device ID (4), driver
//! version (4), pipeline cache UUID (16), payload length (8), BLAKE3 hash of
//! all preceding bytes and the payload (32), then the payload.

use alloc::vec::Vec;

/// The magic number, ending in the format version.
const MAGIC: [u8; 8] = *b"BVKPCv01";
const HASH_LEN: usize = 32;
/// Bytes before the payload.
pub const HEADER_LEN: usize = 8 + 4 + 4 + 4 + 16 + 8 + HASH_LEN;

/// What a cache must have been made by to be loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheIdentity {
    /// `vendorID`.
    pub vendor_id: u32,
    /// `deviceID`.
    pub device_id: u32,
    /// `driverVersion`.
    pub driver_version: u32,
    /// `pipelineCacheUUID`.
    pub pipeline_cache_uuid: [u8; 16],
}

/// Why a cache file was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EnvelopeError {
    /// The file is over the size cap.
    #[error("the cache file is over the size cap")]
    TooLarge,
    /// The file ends inside the header.
    #[error("the cache file is truncated")]
    Truncated,
    /// The file isn't a cache this crate wrote.
    #[error("the cache file has the wrong magic number")]
    BadMagic,
    /// The cache came from another device or driver.
    #[error("the cache was made with another {0}")]
    Mismatch(&'static str),
    /// The payload length doesn't match the file.
    #[error("the cache file's length doesn't match its header")]
    LengthMismatch,
    /// The contents don't match their hash.
    #[error("the cache file's hash doesn't match its contents")]
    HashMismatch,
}

/// The header fields before the hash.
fn fields(identity: &CacheIdentity, payload_len: u64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_LEN);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&identity.vendor_id.to_le_bytes());
    bytes.extend_from_slice(&identity.device_id.to_le_bytes());
    bytes.extend_from_slice(&identity.driver_version.to_le_bytes());
    bytes.extend_from_slice(&identity.pipeline_cache_uuid);
    bytes.extend_from_slice(&payload_len.to_le_bytes());
    bytes
}

fn hash(fields: &[u8], payload: &[u8]) -> [u8; HASH_LEN] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(fields);
    hasher.update(payload);
    *hasher.finalize().as_bytes()
}

/// Wraps `payload`, a driver's cache data, for `identity`.
pub(super) fn wrap(identity: &CacheIdentity, payload: &[u8]) -> Vec<u8> {
    let mut file = fields(identity, payload.len() as u64);
    let digest = hash(&file, payload);
    file.extend_from_slice(&digest);
    file.extend_from_slice(payload);
    file
}

/// The payload of `file` if it is whole, unaltered, at most `max_size`
/// bytes, and made for `identity`.
pub fn unwrap<'a>(
    identity: &CacheIdentity,
    file: &'a [u8],
    max_size: usize,
) -> Result<&'a [u8], EnvelopeError> {
    if file.len() > max_size {
        return Err(EnvelopeError::TooLarge);
    }
    let (header, payload) = file
        .split_at_checked(HEADER_LEN)
        .ok_or(EnvelopeError::Truncated)?;
    let (stored_fields, stored_hash) = header.split_at(HEADER_LEN - HASH_LEN);
    if stored_fields[..8] != MAGIC {
        return Err(EnvelopeError::BadMagic);
    }
    let length_bytes = &stored_fields[stored_fields.len() - 8..];
    let length = u64::from_le_bytes(
        length_bytes
            .try_into()
            .map_err(|_| EnvelopeError::Truncated)?,
    );
    if u64::try_from(payload.len()).ok() != Some(length) {
        return Err(EnvelopeError::LengthMismatch);
    }
    if hash(stored_fields, payload) != stored_hash {
        return Err(EnvelopeError::HashMismatch);
    }
    check_identity(identity, stored_fields)?;
    Ok(payload)
}

/// Compares the stored identity, after a good hash, to name what differs.
fn check_identity(identity: &CacheIdentity, stored_fields: &[u8]) -> Result<(), EnvelopeError> {
    let expected = fields(identity, 0);
    let ranges = [
        (8..12, "vendor"),
        (12..16, "device"),
        (16..20, "driver version"),
        (20..36, "pipeline cache UUID"),
    ];
    match ranges
        .into_iter()
        .find(|(range, _)| stored_fields[range.clone()] != expected[range.clone()])
    {
        Some((_, field)) => Err(EnvelopeError::Mismatch(field)),
        None => Ok(()),
    }
}
