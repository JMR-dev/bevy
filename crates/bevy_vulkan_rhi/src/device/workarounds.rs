//! Driver bugs the backend works around.
//!
//! Most are decided once per device, as the flags of [`Workarounds`].
//! The two below are always on, for every vendor and driver version,
//! because what they do is also correct by the spec. Each names the
//! driver that needs it and how to check whether it still does.
//!
//! # Empty arrays are null
//!
//! NVIDIA 620.85.02 on Linux segfaults in `libnvidia-glcore` inside
//! `vkCmdControlVideoCodingKHR` when the chained
//! `VkVideoEncodeRateControlInfoKHR` has `layerCount` 0 and a non-null
//! `pLayers`, seen with `RESET | ENCODE_RATE_CONTROL` and rate control
//! disabled on an H.264 encode session. The spec only constrains
//! `pLayers` when `layerCount` isn't 0
//! (`VUID-VkVideoEncodeRateControlInfoKHR-pLayers-parameter`), so the
//! driver must not read it. ash's slice setters pass an empty slice's
//! dangling pointer, so the crate sets an optional array only when it
//! has entries, through `non_empty` in `src/non_empty.rs`. The crash site
//! is `raw_rate_control` in `commands/video_encode.rs`; the same guard
//! covers the other extension arrays that may be empty (video reference
//! slots, H.264 parameter sets, optical flow regions and others).
//!
//! There is no device test for it, since the crash would kill the test
//! binary. Recheck with the standalone C reproducer filed with the NVIDIA
//! report (kept outside this repository): it crashes with a non-null
//! `pLayers` while the bug is present and runs cleanly with a null one.
//!
//! # Encode feedback is read as 32-bit words
//!
//! NVIDIA 620.85.02 on Linux writes `VK_QUERY_TYPE_VIDEO_ENCODE_FEEDBACK_KHR`
//! values as 32-bit words even when `vkGetQueryPoolResults` is given
//! `VK_QUERY_RESULT_64_BIT`: an encode at offset 0 that wrote 297 bytes
//! reads back as `[0x129_0000_0000, 0, 1]` instead of `[0, 0x129, 1]`.
//! The status lands right; the values before it are packed in pairs.
//! `QueryPool::results` in `query/pool.rs` reads every status-reporting
//! query as 32-bit words and widens them with `widen_status_words` in
//! `query/kind.rs`. That is exact while offsets and sizes in the
//! bitstream buffer fit in 32 bits, that is, for buffers under 4 GiB.
//!
//! Recheck with the ignored device test
//! `video::encode_feedback_canary::canary_nvidia_encode_feedback_64bit`,
//! which passes either way and prints
//! `CANARY nvidia-encode-feedback-64bit: present` or `fixed`.

use ash::vk;

/// PCI vendor ID of NVIDIA.
const NVIDIA: u32 = 0x10DE;

/// Every stage synchronization2 counts as a transfer.
const TRANSFER_STAGES: vk::PipelineStageFlags2 = vk::PipelineStageFlags2::from_raw(
    vk::PipelineStageFlags2::ALL_TRANSFER.as_raw()
        | vk::PipelineStageFlags2::COPY.as_raw()
        | vk::PipelineStageFlags2::BLIT.as_raw()
        | vk::PipelineStageFlags2::RESOLVE.as_raw()
        | vk::PipelineStageFlags2::CLEAR.as_raw()
        | vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_COPY_KHR.as_raw(),
);

/// Workarounds for one device. A plain struct of named flags, so each one
/// reads at its use site.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Workarounds {
    /// NVIDIA's `vkCmdFillBuffer` corrupts fills of 4096 bytes or more whose
    /// offset isn't a multiple of 16, so such fills are split in two. The
    /// same workaround lives in wgpu-hal.
    pub split_large_unaligned_fills: bool,
    /// On NVIDIA 620.85.02, a barrier whose source stage is COPY or
    /// `ALL_TRANSFER` fails to order a `vkCmdCopyBuffer` against later
    /// transfers when a `vkCmdCopyBufferToImage` was recorded between them,
    /// though sync validation finds nothing wrong. Adding `ALL_COMMANDS` to
    /// the source stage restores the ordering.
    pub widen_transfer_source_stages: bool,
    /// NVIDIA 620.85.02 closes the descriptor of a memory import even when
    /// `vkAllocateMemory` fails, though only a successful import takes it.
    /// It then counts as taken either way, since closing it again could
    /// close a file another thread has opened since. Failed semaphore and
    /// fence imports leave it open, as they should.
    pub failed_import_closes_fd: bool,
}

impl Workarounds {
    /// The workarounds a device from `vendor_id` needs.
    pub fn for_vendor(vendor_id: u32) -> Self {
        Self {
            split_large_unaligned_fills: vendor_id == NVIDIA,
            widen_transfer_source_stages: vendor_id == NVIDIA,
            failed_import_closes_fd: vendor_id == NVIDIA,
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

/// The source stage to record for a barrier whose source stage is `stage`.
pub fn barrier_source_stage(
    workarounds: Workarounds,
    stage: vk::PipelineStageFlags2,
) -> vk::PipelineStageFlags2 {
    let transfer = stage.intersects(TRANSFER_STAGES);
    if workarounds.widen_transfer_source_stages && transfer {
        stage | vk::PipelineStageFlags2::ALL_COMMANDS
    } else {
        stage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVIDIA_FIXES: Workarounds = Workarounds {
        split_large_unaligned_fills: true,
        widen_transfer_source_stages: true,
        failed_import_closes_fd: true,
    };

    #[test]
    fn only_nvidia_splits_fills() {
        assert_eq!(Workarounds::for_vendor(0x10DE), NVIDIA_FIXES);
        // Mesa's lavapipe reports vendor 0x10005.
        assert_eq!(Workarounds::for_vendor(0x10005), Workarounds::default());
    }

    #[test]
    fn transfer_source_stages_widen_to_all_commands_on_nvidia() {
        use ash::vk::PipelineStageFlags2 as S;
        assert_eq!(
            barrier_source_stage(NVIDIA_FIXES, S::ALL_TRANSFER),
            S::ALL_TRANSFER | S::ALL_COMMANDS
        );
        assert_eq!(
            barrier_source_stage(NVIDIA_FIXES, S::COPY | S::FRAGMENT_SHADER),
            S::COPY | S::FRAGMENT_SHADER | S::ALL_COMMANDS
        );
        for stage in [S::NONE, S::FRAGMENT_SHADER, S::COLOR_ATTACHMENT_OUTPUT] {
            assert_eq!(barrier_source_stage(NVIDIA_FIXES, stage), stage);
        }
        assert_eq!(
            barrier_source_stage(Workarounds::default(), S::ALL_TRANSFER),
            S::ALL_TRANSFER
        );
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
