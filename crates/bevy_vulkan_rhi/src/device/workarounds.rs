//! Driver bugs the backend works around, decided once per device.

/// PCI vendor ID of NVIDIA.
const NVIDIA: u32 = 0x10DE;

/// Workarounds for one device. A plain struct of named flags, so each one
/// reads at its use site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Workarounds {
    /// NVIDIA's `vkCmdFillBuffer` corrupts fills of 4096 bytes or more whose
    /// offset isn't a multiple of 16, so such fills are split in two. The
    /// same workaround lives in wgpu-hal.
    pub split_large_unaligned_fills: bool,
}

impl Workarounds {
    /// The workarounds a device from `vendor_id` needs.
    pub fn for_vendor(vendor_id: u32) -> Self {
        Self {
            split_large_unaligned_fills: vendor_id == NVIDIA,
        }
    }
}

/// The `(offset, size)` fills that cover `size` bytes at `offset`, split
/// when `workarounds` require it.
pub fn fill_ranges(workarounds: Workarounds, offset: u64, size: u64) -> [Option<(u64, u64)>; 2] {
    let split =
        workarounds.split_large_unaligned_fills && size >= 4096 && !offset.is_multiple_of(16);
    if !split {
        return [Some((offset, size)), None];
    }
    let aligned = offset.next_multiple_of(16);
    let prefix = aligned - offset;
    [Some((offset, prefix)), Some((aligned, size - prefix))]
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVIDIA_FIXES: Workarounds = Workarounds {
        split_large_unaligned_fills: true,
    };

    #[test]
    fn only_nvidia_splits_fills() {
        assert_eq!(Workarounds::for_vendor(0x10DE), NVIDIA_FIXES);
        // Mesa's lavapipe reports vendor 0x10005.
        assert_eq!(Workarounds::for_vendor(0x10005), Workarounds::default());
    }

    #[test]
    fn large_unaligned_fills_split_at_the_next_16_bytes() {
        assert_eq!(
            fill_ranges(NVIDIA_FIXES, 4, 8192),
            [Some((4, 12)), Some((16, 8180))]
        );
    }

    #[test]
    fn small_or_aligned_fills_stay_whole() {
        for (offset, size) in [(4, 4092), (16, 8192), (0, 4096)] {
            assert_eq!(
                fill_ranges(NVIDIA_FIXES, offset, size),
                [Some((offset, size)), None]
            );
        }
        assert_eq!(
            fill_ranges(Workarounds::default(), 4, 8192),
            [Some((4, 8192)), None]
        );
    }
}
