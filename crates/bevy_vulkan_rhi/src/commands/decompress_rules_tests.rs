//! Unit tests for the memory decompression checks.

use core::mem::size_of;

use ash::vk;
use ash::vk::MemoryDecompressionMethodFlagsNV as Method;

use super::decompress_rules::{check_indirect_regions, check_regions, MAX_GDEFLATE_OUTPUT, REGION};
use super::CommandError;

fn region(src: u64, dst: u64, compressed: u64, decompressed: u64) -> vk::DecompressMemoryRegionNV {
    vk::DecompressMemoryRegionNV {
        src_address: src,
        dst_address: dst,
        compressed_size: compressed,
        decompressed_size: decompressed,
        decompression_method: Method::GDEFLATE_1_0,
    }
}

#[test]
fn a_region_command_is_vulkans_struct() {
    assert_eq!(size_of::<vk::DecompressMemoryRegionNV>(), REGION as usize);
}

#[test]
fn regions_are_aligned_sized_and_apart() {
    let good = region(0x1000, 0x2000, 128, MAX_GDEFLATE_OUTPUT);
    assert!(check_regions(&[good], Method::GDEFLATE_1_0).is_ok());
    let misaligned = [
        region(0x1002, 0x2000, 128, 64),
        region(0x1000, 0x2001, 128, 64),
    ];
    for bad in misaligned {
        assert!(matches!(
            check_regions(&[bad], Method::GDEFLATE_1_0),
            Err(CommandError::Misaligned(_))
        ));
    }
    let invalid = [
        region(0x1000, 0x2000, 0, 64),
        region(0x1000, 0x2000, 128, 0),
        region(0x1000, 0x2000, 128, MAX_GDEFLATE_OUTPUT + 4),
        region(0x1000, 0x1040, 128, 64),
        region(0x1040, 0x1000, 128, 128),
    ];
    for bad in invalid {
        assert!(
            matches!(
                check_regions(&[bad], Method::GDEFLATE_1_0),
                Err(CommandError::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    assert!(check_regions(&[], Method::GDEFLATE_1_0).is_err());
}

#[test]
fn regions_name_one_method_the_device_supports() {
    let mut unsupported = region(0x1000, 0x2000, 128, 64);
    unsupported.decompression_method = Method::from_raw(2);
    assert!(matches!(
        check_regions(&[unsupported], Method::GDEFLATE_1_0),
        Err(CommandError::Invalid(_))
    ));
    let mut two_methods = unsupported;
    two_methods.decompression_method = Method::from_raw(3);
    assert!(matches!(
        check_regions(&[two_methods], Method::from_raw(3)),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn indirect_regions_are_aligned_and_strided_by_whole_commands() {
    assert!(check_indirect_regions(0x1000, 0x2000, REGION).is_ok());
    for (commands, count, stride) in [
        (0x1002, 0x2000, REGION),
        (0x1000, 0x2002, REGION),
        (0x1000, 0x2000, 36),
        (0x1000, 0x2000, 42),
    ] {
        assert!(matches!(
            check_indirect_regions(commands, count, stride),
            Err(CommandError::Misaligned(_))
        ));
    }
}
