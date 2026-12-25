//! The header of a serialized acceleration structure, as
//! `vkCmdCopyAccelerationStructureToMemoryKHR` writes it. Pure: no Vulkan
//! calls.

use super::rules::AccelError;

/// Bytes before the bottom-level handles: two UUIDs and three sizes.
pub const HEADER_SIZE: usize = 56;
/// The alignment of a serialized structure's address.
pub const SERIAL_ALIGNMENT: u64 = 256;

/// What a serialized structure says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerializedHeader {
    /// The driver and compatibility UUIDs, for
    /// [`AccelerationStructure::is_compatible`](super::AccelerationStructure::is_compatible).
    pub version: [u8; 32],
    /// Bytes of the whole serialized structure, header included.
    pub serialized_size: u64,
    /// The size of a structure to deserialize it into.
    pub deserialized_size: u64,
    /// Bottom-level handles after the header; zero for a bottom level.
    pub bottom_level_count: u64,
}

impl SerializedHeader {
    /// Reads the header at the start of `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Self, AccelError> {
        let Some(header) = bytes.first_chunk::<HEADER_SIZE>() else {
            return Err(AccelError::TooSmall {
                what: "a serialized header",
                size: bytes.len() as u64,
                needed: HEADER_SIZE as u64,
            });
        };
        let (version, sizes) = header.split_at(32);
        let word = |index: usize| {
            let mut value = [0_u8; 8];
            value.copy_from_slice(&sizes[index * 8..index * 8 + 8]);
            u64::from_le_bytes(value)
        };
        let parsed = Self {
            version: version.try_into().unwrap_or([0; 32]),
            serialized_size: word(0),
            deserialized_size: word(1),
            bottom_level_count: word(2),
        };
        parsed.check()?;
        Ok(parsed)
    }

    fn check(&self) -> Result<(), AccelError> {
        if self.deserialized_size == 0 {
            return Err(AccelError::Invalid("a serialized structure has no size"));
        }
        let needed = self
            .bottom_level_count
            .checked_mul(8)
            .and_then(|handles| handles.checked_add(HEADER_SIZE as u64));
        match needed {
            Some(needed) if needed <= self.serialized_size => Ok(()),
            _ => Err(AccelError::Invalid(
                "a serialized structure's handles overrun its size",
            )),
        }
    }
}
