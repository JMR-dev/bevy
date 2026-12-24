use ash::vk;

use super::indirect::{indirect2_arguments, INDIRECT2_SIZE};

fn region(device_address: u64, stride: u64, size: u64) -> vk::StridedDeviceAddressRegionKHR {
    vk::StridedDeviceAddressRegionKHR {
        device_address,
        stride,
        size,
    }
}

fn word(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[test]
fn the_arguments_match_vulkans_struct() {
    assert_eq!(
        INDIRECT2_SIZE,
        size_of::<vk::TraceRaysIndirectCommand2KHR>()
    );
    let regions = [
        region(0x1000, 32, 32),
        region(0x1040, 32, 64),
        region(0x1080, 48, 48),
        region(0, 0, 0),
    ];
    let bytes = indirect2_arguments(&regions, [4, 2, 1]);
    assert_eq!(bytes.len(), INDIRECT2_SIZE);
    assert_eq!((word(&bytes, 0), word(&bytes, 8)), (0x1000, 32));
    assert_eq!(
        (word(&bytes, 16), word(&bytes, 24), word(&bytes, 32)),
        (0x1040, 64, 32)
    );
    assert_eq!(
        (word(&bytes, 40), word(&bytes, 48), word(&bytes, 56)),
        (0x1080, 48, 48)
    );
    assert_eq!(word(&bytes, 64), 0);
    assert_eq!(bytes[88..100], [4, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0]);
}
