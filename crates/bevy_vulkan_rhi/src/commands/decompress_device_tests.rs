//! Device tests for NVIDIA's memory decompression, decoding `GDeflate`
//! streams from the test-only encoder.

use alloc::sync::Arc;
use alloc::vec::Vec;

use ash::vk;
use ash::vk::MemoryDecompressionMethodFlagsNV as Method;

use super::gate::assert_unmappable_while_pending;
use super::CommandError;
use crate::barrier::Access;
use crate::buffer::Buffer;
use crate::device_request::DeviceRequest;
use crate::error::VulkanError;
use crate::memory::MemoryUsage;
use crate::test_fixture::{address, assert_refused, read, Fixture};
use crate::test_gdeflate::encode_literals;
use crate::test_support::{support_for, test_device, test_device_with, TestDevice};

const REGION: u32 = 40;
/// Zero bytes after a stream, so the decoder's last reads stay inside it.
const PADDING: usize = 128;

/// A device with memory decompression and buffer addresses, or `None`
/// when the GPU lacks them.
fn decompress_device(test_name: &'static str) -> Option<TestDevice> {
    let extension = ash::nv::memory_decompression::NAME;
    support_for(test_name, &[extension], &["memoryDecompression"])?;
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let features = &mut request.features;
    features
        .enable(|f: vk::PhysicalDeviceMemoryDecompressionFeaturesNV| f.memory_decompression(true));
    features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.buffer_device_address(true));
    test_device_with(test_name, &request)
}

/// Bytes worth decoding: every byte value, then a repeating ramp.
fn sample() -> Vec<u8> {
    (0..1024_u32).map(|index| (index * 7 % 256) as u8).collect()
}

/// The sample, encoded and padded, in a buffer; and an empty buffer for
/// its decoded bytes.
fn source_and_target(fixture: &Fixture) -> (Arc<Buffer>, Arc<Buffer>) {
    let mut stream = encode_literals(&sample());
    stream.resize(stream.len() + PADDING, 0);
    let source = fixture.buffer(&stream, vk::BufferUsageFlags::empty(), MemoryUsage::Upload);
    let empty = vec![0; sample().len()];
    let target = fixture.buffer(&empty, vk::BufferUsageFlags::empty(), MemoryUsage::Readback);
    (source, target)
}

fn region(source: &Buffer, target: &Buffer) -> vk::DecompressMemoryRegionNV {
    vk::DecompressMemoryRegionNV {
        src_address: address(source),
        dst_address: address(target),
        compressed_size: source.size(),
        decompressed_size: target.size(),
        decompression_method: Method::GDEFLATE_1_0,
    }
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decompresses_a_gdeflate_stream() {
    let Some(test) = decompress_device("decompresses_a_gdeflate_stream") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (source, target) = source_and_target(&fixture);
    let regions = [region(&source, &target)];
    fixture.run(|recorder| {
        // SAFETY: the region lies inside the two buffers, which outlive
        // the wait.
        unsafe { recorder.decompress_memory(&regions) }.unwrap();
        recorder
            .memory_barrier(&[Access::General], &[Access::HostRead])
            .unwrap();
    });
    assert_eq!(read(&target), sample());
    drop((source, target, fixture));
    test.finish();
}

/// The bytes of a `VkDecompressMemoryRegionNV`.
fn region_bytes(region: &vk::DecompressMemoryRegionNV) -> Vec<u8> {
    let fields = [
        region.src_address,
        region.dst_address,
        region.compressed_size,
        region.decompressed_size,
        region.decompression_method.as_raw(),
    ];
    fields
        .iter()
        .flat_map(|field| field.to_le_bytes())
        .collect()
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decompresses_regions_the_gpu_lists() {
    let Some(test) = decompress_device("decompresses_regions_the_gpu_lists") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (source, target) = source_and_target(&fixture);
    let listed = region_bytes(&region(&source, &target));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&listed, usage, MemoryUsage::Upload);
    let count = fixture.buffer(&1_u32.to_le_bytes(), usage, MemoryUsage::Upload);
    fixture.run(|recorder| {
        // SAFETY: the listed region lies inside the two buffers, which
        // outlive the wait.
        unsafe { recorder.decompress_memory_indirect_count(&commands, 0, &count, 0, REGION) }
            .unwrap();
        recorder
            .memory_barrier(&[Access::General], &[Access::HostRead])
            .unwrap();
    });
    assert_eq!(read(&target), sample());
    drop((source, target, commands, count, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn listed_regions_stay_unmapped_until_the_gpu_reads_them() {
    let Some(test) = decompress_device("listed_regions_stay_unmapped_until_the_gpu_reads_them")
    else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (source, target) = source_and_target(&fixture);
    let listed = region_bytes(&region(&source, &target));
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&listed, usage, MemoryUsage::Upload);
    let count = fixture.buffer(&1_u32.to_le_bytes(), usage, MemoryUsage::Upload);
    let read = [&commands, &count];
    assert_unmappable_while_pending(&test, &fixture.timeline, &read, |recorder| {
        // SAFETY: the listed region lies inside the two buffers, which
        // outlive the wait.
        unsafe { recorder.decompress_memory_indirect_count(&commands, 0, &count, 0, REGION) }
            .unwrap();
    });
    drop((source, target, commands, count, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn refuses_regions_the_rules_forbid() {
    let Some(test) = decompress_device("refuses_regions_the_rules_forbid") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let (source, target) = source_and_target(&fixture);
    let too_big = vk::DecompressMemoryRegionNV {
        decompressed_size: 65_540,
        ..region(&source, &target)
    };
    let usage = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let commands = fixture.buffer(&[0; 40], usage, MemoryUsage::Upload);
    fixture.run(|recorder| {
        // SAFETY: each call is refused before recording.
        unsafe {
            let refused = recorder.decompress_memory(&[too_big]);
            assert!(matches!(
                refused,
                Err(VulkanError::Command(CommandError::Invalid(_)))
            ));
            let short = recorder.decompress_memory_indirect_count(&commands, 0, &commands, 0, 36);
            assert!(matches!(
                short,
                Err(VulkanError::Command(CommandError::Misaligned(_)))
            ));
            // The last multiple of 4: past the end of the address space from
            // any buffer.
            let huge = u64::MAX - 3;
            for (offset, count_offset) in [(4, 0), (huge, 0), (0, huge)] {
                let past_end = recorder.decompress_memory_indirect_count(
                    &commands,
                    offset,
                    &commands,
                    count_offset,
                    REGION,
                );
                assert!(matches!(
                    past_end,
                    Err(VulkanError::Command(CommandError::OutOfRange { .. }))
                ));
            }
        }
    });
    drop((source, target, commands, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn listed_regions_and_counts_need_indirect_buffers() {
    let Some(test) = decompress_device("listed_regions_and_counts_need_indirect_buffers") else {
        return;
    };
    let fixture = Fixture::new(&test);
    let indirect = vk::BufferUsageFlags::INDIRECT_BUFFER;
    let listed = fixture.buffer(&[0; 40], indirect, MemoryUsage::Upload);
    let plain = fixture.buffer(&[0; 40], vk::BufferUsageFlags::empty(), MemoryUsage::Upload);
    fixture.run(|recorder| {
        for (commands, count) in [(&plain, &listed), (&listed, &plain)] {
            // SAFETY: the count is zero, so nothing is decompressed.
            let refused =
                unsafe { recorder.decompress_memory_indirect_count(commands, 0, count, 0, REGION) };
            assert!(matches!(
                refused,
                Err(VulkanError::Command(CommandError::MissingUsage(
                    "INDIRECT_BUFFER"
                )))
            ));
        }
    });
    drop((listed, plain, fixture));
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decompression_needs_the_extension() {
    let Some(test) = test_device("decompression_needs_the_extension") else {
        return;
    };
    let fixture = Fixture::new(&test);
    fixture.run(|recorder| {
        let region = vk::DecompressMemoryRegionNV::default();
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.decompress_memory(&[region]) };
        assert!(matches!(
            refused,
            Err(VulkanError::Command(CommandError::NeedsExtension(_)))
        ));
    });
    drop(fixture);
    test.finish();
}

#[test]
#[ignore = "needs a Vulkan device"]
fn decompression_needs_the_feature() {
    let name = "decompression_needs_the_feature";
    let extension = ash::nv::memory_decompression::NAME;
    if support_for(name, &[extension], &[]).is_none() {
        return;
    }
    let mut request = DeviceRequest::default();
    request.extensions.push(extension);
    let Some(test) = test_device_with(name, &request) else {
        return;
    };
    let fixture = Fixture::new(&test);
    fixture.run(|recorder| {
        let region = vk::DecompressMemoryRegionNV::default();
        // SAFETY: refused before recording.
        let refused = unsafe { recorder.decompress_memory(&[region]) };
        assert_refused(
            refused,
            CommandError::FeatureNotEnabled("memoryDecompression"),
        );
    });
    drop(fixture);
    test.finish();
}
