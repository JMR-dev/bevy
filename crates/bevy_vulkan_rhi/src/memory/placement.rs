//! Where an allocation goes, decided without Vulkan calls so it can be unit tested.

use ash::vk;
use gpu_allocator::MemoryLocation;

/// What the CPU does with a resource's memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryUsage {
    /// Only the GPU touches it.
    #[default]
    DeviceLocal,
    /// The CPU writes it and the GPU reads it.
    Upload,
    /// The GPU writes it and the CPU reads it.
    Readback,
    /// Only the GPU touches it, and only within a render pass, as for
    /// transient attachments; memory may be committed lazily.
    LazilyAllocated,
}

impl MemoryUsage {
    /// Flags a memory type must have.
    pub fn required_flags(self) -> vk::MemoryPropertyFlags {
        match self {
            Self::DeviceLocal | Self::LazilyAllocated => vk::MemoryPropertyFlags::DEVICE_LOCAL,
            Self::Upload | Self::Readback => vk::MemoryPropertyFlags::HOST_VISIBLE,
        }
    }

    /// Flags a memory type should have, when one does.
    pub fn preferred_flags(self) -> vk::MemoryPropertyFlags {
        match self {
            Self::DeviceLocal => vk::MemoryPropertyFlags::DEVICE_LOCAL,
            Self::LazilyAllocated => {
                vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::LAZILY_ALLOCATED
            }
            Self::Upload => {
                vk::MemoryPropertyFlags::HOST_VISIBLE
                    | vk::MemoryPropertyFlags::HOST_COHERENT
                    | vk::MemoryPropertyFlags::DEVICE_LOCAL
            }
            Self::Readback => {
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_CACHED
            }
        }
    }

    /// Whether the CPU maps this memory.
    pub fn is_host_visible(self) -> bool {
        matches!(self, Self::Upload | Self::Readback)
    }

    pub(super) fn location(self) -> MemoryLocation {
        match self {
            Self::DeviceLocal | Self::LazilyAllocated => MemoryLocation::GpuOnly,
            Self::Upload => MemoryLocation::CpuToGpu,
            Self::Readback => MemoryLocation::GpuToCpu,
        }
    }
}

/// What the driver reports through `VkMemoryDedicatedRequirements`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DedicatedRequirements {
    /// The resource would be faster with memory of its own.
    pub prefers: bool,
    /// The resource must have memory of its own.
    pub requires: bool,
}

/// Everything the placement decision depends on.
#[derive(Clone, Copy, Debug)]
pub struct PlacementInput {
    /// How the CPU uses the memory.
    pub usage: MemoryUsage,
    /// Size in bytes, from the memory requirements.
    pub size: u64,
    /// The driver's view on dedicated memory.
    pub dedicated: DedicatedRequirements,
    /// `VkMemoryPriorityAllocateInfoEXT` priority, a hint from 0 to 1.
    pub priority: Option<f32>,
    /// Whether the device enabled the `memoryPriority` feature.
    pub priority_enabled: bool,
    /// Sizes at or above this get memory of their own.
    pub dedicated_threshold: u64,
}

/// Where an allocation goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// A range of a larger block that gpu-allocator manages.
    Suballocated,
    /// Memory of its own, allocated through gpu-allocator.
    Dedicated,
    /// Memory of its own, from `vkAllocateMemory` with a priority chained,
    /// which gpu-allocator can't do.
    RawDedicated {
        /// The priority to chain.
        priority: Option<f32>,
    },
}

/// Decides where an allocation goes. Priority applies only to dedicated
/// allocations, since a suballocation shares its block's priority.
pub fn choose_placement(input: &PlacementInput) -> Placement {
    // gpu-allocator never picks lazily allocated memory types.
    if input.usage == MemoryUsage::LazilyAllocated {
        let priority = input.priority.filter(|_| input.priority_enabled);
        return Placement::RawDedicated { priority };
    }
    let dedicated = input.dedicated.requires
        || input.dedicated.prefers
        || input.size >= input.dedicated_threshold;
    match (dedicated, input.priority) {
        (false, _) => Placement::Suballocated,
        (true, Some(priority)) if input.priority_enabled => Placement::RawDedicated {
            priority: Some(priority),
        },
        (true, _) => Placement::Dedicated,
    }
}

/// The first memory type allowed by `type_bits` that has `preferred` flags,
/// or failing that the first with `required` ones.
pub fn find_memory_type(
    type_bits: u32,
    required: vk::MemoryPropertyFlags,
    preferred: vk::MemoryPropertyFlags,
    types: &[vk::MemoryPropertyFlags],
) -> Option<u32> {
    let allowed = |index: u32, wanted: vk::MemoryPropertyFlags| {
        type_bits & (1 << index) != 0 && types[index as usize].contains(wanted)
    };
    let count = u32::try_from(types.len()).unwrap_or(vk::MAX_MEMORY_TYPES as u32);
    let best = (0..count).find(|&index| allowed(index, required | preferred));
    best.or_else(|| (0..count).find(|&index| allowed(index, required)))
}

/// The memory type for `usage` when the best one has no room, if there is
/// another: uploads can go to memory that the GPU reads from the host. The
/// type they prefer is often a small part of a graphics card's memory.
pub(super) fn fallback_type(
    usage: MemoryUsage,
    type_bits: u32,
    types: &[vk::MemoryPropertyFlags],
) -> Option<u32> {
    if usage != MemoryUsage::Upload {
        return None;
    }
    let on_host = (0..u32::BITS)
        .zip(types)
        .filter(|(_, flags)| !flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL))
        .fold(0, |bits, (index, _)| bits | 1 << index);
    let coherent = vk::MemoryPropertyFlags::HOST_COHERENT;
    find_memory_type(type_bits & on_host, usage.required_flags(), coherent, types)
}

/// The `VkMappedMemoryRange` offset and size covering `len` bytes at
/// `offset`, aligned to `atom` (`nonCoherentAtomSize`). A range reaching the
/// end of the memory object becomes `VK_WHOLE_SIZE`, as the spec requires
/// when the object's size isn't a multiple of the atom.
pub fn atom_range(offset: u64, len: u64, atom: u64, memory_size: u64) -> (u64, u64) {
    let start = offset / atom * atom;
    let end = (offset + len).div_ceil(atom) * atom;
    if end >= memory_size {
        (start, vk::WHOLE_SIZE)
    } else {
        (start, end - start)
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;

    const DL: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::DEVICE_LOCAL;
    const HV: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::HOST_VISIBLE;
    const HC: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::HOST_COHERENT;
    const CACHED: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::HOST_CACHED;

    /// `NVIDIA GeForce RTX 4070 Laptop GPU`, driver 620.85.02.
    fn nvidia_types() -> Vec<vk::MemoryPropertyFlags> {
        vec![
            vk::MemoryPropertyFlags::empty(),
            DL,
            HV | HC,
            HV | HC | CACHED,
            DL | HV | HC,
        ]
    }

    /// llvmpipe, Mesa 26.3.2.
    fn lavapipe_types() -> Vec<vk::MemoryPropertyFlags> {
        vec![DL | HV | HC | CACHED]
    }

    fn input(size: u64) -> PlacementInput {
        PlacementInput {
            usage: MemoryUsage::DeviceLocal,
            size,
            dedicated: DedicatedRequirements::default(),
            priority: None,
            priority_enabled: true,
            dedicated_threshold: 32 << 20,
        }
    }

    #[test]
    fn small_allocations_are_suballocated() {
        assert_eq!(choose_placement(&input(4096)), Placement::Suballocated);
    }

    #[test]
    fn drivers_and_size_can_ask_for_a_dedicated_allocation() {
        let mut prefers = input(4096);
        prefers.dedicated.prefers = true;
        let mut requires = input(4096);
        requires.dedicated.requires = true;
        for case in [prefers, requires, input(32 << 20)] {
            assert_eq!(choose_placement(&case), Placement::Dedicated, "{case:?}");
        }
    }

    #[test]
    fn priority_takes_the_raw_path_only_for_dedicated_allocations() {
        let mut large = input(64 << 20);
        large.priority = Some(0.9);
        assert_eq!(
            choose_placement(&large),
            Placement::RawDedicated {
                priority: Some(0.9)
            }
        );

        let mut small = input(4096);
        small.priority = Some(0.9);
        assert_eq!(choose_placement(&small), Placement::Suballocated);

        large.priority_enabled = false;
        assert_eq!(choose_placement(&large), Placement::Dedicated);
    }

    #[test]
    fn finds_the_first_type_with_the_required_flags() {
        let types = nvidia_types();
        assert_eq!(find_memory_type(u32::MAX, DL, DL, &types), Some(1));
        assert_eq!(find_memory_type(u32::MAX, HV, HV, &types), Some(2));
    }

    #[test]
    fn prefers_types_with_the_preferred_flags() {
        let types = nvidia_types();
        assert_eq!(find_memory_type(u32::MAX, HV, HV | CACHED, &types), Some(3));
        assert_eq!(find_memory_type(u32::MAX, DL, DL | HV, &types), Some(4));
    }

    #[test]
    fn honors_the_resource_type_bits() {
        let types = nvidia_types();
        assert_eq!(find_memory_type(0b10010, HV, HV, &types), Some(4));
        assert_eq!(find_memory_type(0b00010, HV, HV, &types), None);
    }

    #[test]
    fn uploads_fall_back_to_memory_the_gpu_reads_from_the_host() {
        let nvidia = nvidia_types();
        let upload = MemoryUsage::Upload;
        let first = find_memory_type(
            u32::MAX,
            upload.required_flags(),
            upload.preferred_flags(),
            &nvidia,
        );
        assert_eq!(first, Some(4));
        assert_eq!(fallback_type(upload, u32::MAX, &nvidia), Some(2));
        // The resource can't use the coherent type, so any other will do.
        assert_eq!(fallback_type(upload, 0b11000, &nvidia), Some(3));
        assert_eq!(fallback_type(upload, 0b10000, &nvidia), None);
        // An integrated GPU's memory is all one heap.
        assert_eq!(fallback_type(upload, u32::MAX, &lavapipe_types()), None);
        for usage in [
            MemoryUsage::DeviceLocal,
            MemoryUsage::LazilyAllocated,
            MemoryUsage::Readback,
        ] {
            assert_eq!(fallback_type(usage, u32::MAX, &nvidia), None, "{usage:?}");
        }
    }

    #[test]
    fn lavapipe_has_one_type_for_everything() {
        let types = lavapipe_types();
        for (required, preferred) in [(DL, DL), (HV, HV | CACHED), (HV | HC, HV | HC)] {
            assert_eq!(find_memory_type(1, required, preferred, &types), Some(0));
        }
    }

    #[test]
    fn lazily_allocated_memory_takes_the_raw_path_and_prefers_lazy_types() {
        let mut lazy = input(4096);
        lazy.usage = MemoryUsage::LazilyAllocated;
        assert_eq!(
            choose_placement(&lazy),
            Placement::RawDedicated { priority: None }
        );
        let lazy_flags = vk::MemoryPropertyFlags::LAZILY_ALLOCATED;
        assert_eq!(MemoryUsage::LazilyAllocated.required_flags(), DL);
        assert_eq!(
            MemoryUsage::LazilyAllocated.preferred_flags(),
            DL | lazy_flags
        );
        assert!(!MemoryUsage::LazilyAllocated.is_host_visible());
        // Neither GPU here has a lazily allocated type, so plain device-local
        // memory serves.
        let types = nvidia_types();
        assert_eq!(
            find_memory_type(u32::MAX, DL, DL | lazy_flags, &types),
            Some(1)
        );
    }

    #[test]
    fn host_usages_map_to_flags() {
        assert_eq!(MemoryUsage::DeviceLocal.required_flags(), DL);
        assert_eq!(MemoryUsage::Upload.required_flags(), HV);
        assert_eq!(MemoryUsage::Readback.preferred_flags(), HV | CACHED);
        assert!(!MemoryUsage::DeviceLocal.is_host_visible());
        assert!(MemoryUsage::Readback.is_host_visible());
    }

    #[test]
    fn flush_ranges_are_aligned_to_the_atom() {
        // 64-byte atoms, a 1024-byte memory object.
        assert_eq!(atom_range(100, 10, 64, 1024), (64, 64));
        assert_eq!(atom_range(0, 64, 64, 1024), (0, 64));
        assert_eq!(atom_range(60, 10, 64, 1024), (0, 128));
    }

    #[test]
    fn flush_ranges_that_reach_the_end_use_the_whole_size() {
        assert_eq!(atom_range(1000, 20, 64, 1020), (960, vk::WHOLE_SIZE));
        assert_eq!(atom_range(0, 1024, 64, 1024), (0, vk::WHOLE_SIZE));
    }
}
