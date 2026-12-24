//! Checks for sparse resources and their binds, made before Vulkan sees
//! them. Pure: no Vulkan calls.

use ash::vk;

/// Why a sparse resource or bind was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SparseError {
    /// A feature the resource needs isn't enabled.
    #[error("{0} isn't enabled")]
    FeatureNotEnabled(&'static str),
    /// An offset or size isn't a multiple of what the resource needs.
    #[error("{what} {value} isn't a multiple of {alignment}")]
    Unaligned {
        /// Which value.
        what: &'static str,
        /// The value.
        value: u64,
        /// What it must be a multiple of.
        alignment: u64,
    },
    /// A bind reaches past the resource or its memory.
    #[error("{what} ends at {end}, past {size}")]
    OutOfRange {
        /// What reaches too far.
        what: &'static str,
        /// Where it ends.
        end: u64,
        /// The size it must stay within.
        size: u64,
    },
    /// The resource isn't sparse, or is sparse where bound memory is needed.
    #[error("{0}")]
    Invalid(&'static str),
}

/// The device's sparse features.
#[derive(Clone, Copy, Debug, Default)]
pub struct SparseFeatures {
    /// `sparseBinding`.
    pub binding: bool,
    /// `sparseResidencyBuffer`.
    pub residency_buffer: bool,
    /// `sparseResidencyImage2D`.
    pub residency_image_2d: bool,
    /// `sparseResidencyImage3D`.
    pub residency_image_3d: bool,
    /// `sparseResidencyAliased`.
    pub residency_aliased: bool,
    /// The multisampled counts `sparseResidency{2,4,8,16}Samples` allow.
    pub residency_samples: vk::SampleCountFlags,
}

/// What kind of resource is sparse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparseKind {
    /// A buffer.
    Buffer,
    /// A 2D image with this many samples.
    Image2D(vk::SampleCountFlags),
    /// A 3D image.
    Image3D,
}

/// How a resource uses sparse memory beyond binding it whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SparseUse {
    /// Parts may be left unbound.
    pub residency: bool,
    /// Memory may back more than one place at once.
    pub aliased: bool,
}

/// Checks the device's features allow `kind` to use sparse memory as `use_`
/// says.
pub fn check_features(
    kind: SparseKind,
    use_: SparseUse,
    features: &SparseFeatures,
) -> Result<(), SparseError> {
    require(features.binding, "sparseBinding")?;
    if use_.aliased {
        require(features.residency_aliased, "sparseResidencyAliased")?;
    }
    if !use_.residency {
        return Ok(());
    }
    match kind {
        SparseKind::Buffer => require(features.residency_buffer, "sparseResidencyBuffer"),
        SparseKind::Image3D => require(features.residency_image_3d, "sparseResidencyImage3D"),
        SparseKind::Image2D(samples) => {
            require(features.residency_image_2d, "sparseResidencyImage2D")?;
            check_samples(samples, features.residency_samples)
        }
    }
}

/// The sparse kind of an image of `image_type` with `samples`. Only 2D
/// and 3D images can be resident; a 1D image can only be bound whole,
/// which needs nothing beyond what a 2D image does.
pub fn image_kind(
    image_type: vk::ImageType,
    samples: vk::SampleCountFlags,
    residency: bool,
) -> Result<SparseKind, SparseError> {
    match image_type {
        vk::ImageType::TYPE_3D => Ok(SparseKind::Image3D),
        vk::ImageType::TYPE_1D if residency => {
            Err(SparseError::Invalid("a 1D image can't be sparse resident"))
        }
        _ => Ok(SparseKind::Image2D(samples)),
    }
}

fn check_samples(
    samples: vk::SampleCountFlags,
    allowed: vk::SampleCountFlags,
) -> Result<(), SparseError> {
    const NAMES: [(vk::SampleCountFlags, &str); 4] = [
        (vk::SampleCountFlags::TYPE_2, "sparseResidency2Samples"),
        (vk::SampleCountFlags::TYPE_4, "sparseResidency4Samples"),
        (vk::SampleCountFlags::TYPE_8, "sparseResidency8Samples"),
        (vk::SampleCountFlags::TYPE_16, "sparseResidency16Samples"),
    ];
    match NAMES.iter().find(|(count, _)| *count == samples) {
        Some(&(count, name)) => require(allowed.contains(count), name),
        None => Ok(()),
    }
}

fn require(enabled: bool, name: &'static str) -> Result<(), SparseError> {
    if enabled {
        Ok(())
    } else {
        Err(SparseError::FeatureNotEnabled(name))
    }
}

/// Checks a bind of `size` bytes at `offset` covers whole pages of
/// `alignment` bytes, or ends at the end of a resource of `resource_size`.
pub fn check_range(
    resource_size: u64,
    alignment: u64,
    offset: u64,
    size: u64,
) -> Result<(), SparseError> {
    if size == 0 {
        return Err(SparseError::Invalid("a bind covers no bytes"));
    }
    aligned("a bind's offset", offset, alignment)?;
    let end = offset.saturating_add(size);
    within("a bind", end, resource_size)?;
    if end == resource_size {
        return Ok(());
    }
    aligned("a bind's size", size, alignment)
}

/// Checks a metadata bind of `size` bytes at `offset` lies in the metadata of
/// an image with `layers` layers, whose aspects need `aspects`. It can span
/// layers if there is nothing else between their metadata.
pub(super) fn check_metadata(
    aspects: &[vk::SparseImageMemoryRequirements],
    layers: u32,
    (offset, size): (u64, u64),
) -> Result<(), SparseError> {
    let is_metadata = |aspect: &&vk::SparseImageMemoryRequirements| {
        let mask = aspect.format_properties.aspect_mask;
        mask.contains(vk::ImageAspectFlags::METADATA)
    };
    let metadata = aspects
        .iter()
        .find(is_metadata)
        .ok_or(SparseError::Invalid("the image has no metadata to bind"))?;
    let shared = vk::SparseImageFormatFlags::SINGLE_MIPTAIL;
    let regions = if metadata.format_properties.flags.contains(shared) {
        1
    } else {
        layers
    };
    let tail = metadata.image_mip_tail_size;
    let adjoining = metadata.image_mip_tail_stride == tail;
    let (regions, region_size) = if adjoining {
        (1, tail.saturating_mul(regions.into()))
    } else {
        (regions, tail)
    };
    let end = offset.saturating_add(size);
    let covers = |region: u32| {
        let before = metadata.image_mip_tail_stride.saturating_mul(region.into());
        let start = metadata.image_mip_tail_offset.saturating_add(before);
        let region_end = start.saturating_add(region_size);
        start <= offset && end <= region_end
    };
    if (0..regions).any(covers) {
        Ok(())
    } else {
        Err(SparseError::Invalid(
            "a metadata bind lies in the image's metadata",
        ))
    }
}

/// Checks `size` bytes of memory at `offset` in a block of `block_size`
/// bytes start on `alignment`.
pub fn check_memory(
    block_size: u64,
    alignment: u64,
    offset: u64,
    size: u64,
) -> Result<(), SparseError> {
    aligned("a bind's memory offset", offset, alignment)?;
    within("a bind's memory", offset.saturating_add(size), block_size)
}

fn aligned(what: &'static str, value: u64, alignment: u64) -> Result<(), SparseError> {
    if alignment == 0 || value.is_multiple_of(alignment) {
        Ok(())
    } else {
        Err(SparseError::Unaligned {
            what,
            value,
            alignment,
        })
    }
}

/// Checks `what`, which ends at `end`, stays within `size`.
pub fn within(what: &'static str, end: u64, size: u64) -> Result<(), SparseError> {
    if end <= size {
        Ok(())
    } else {
        Err(SparseError::OutOfRange { what, end, size })
    }
}

/// The size of mip `level` of an image whose level 0 is `base`.
pub fn mip_extent(base: vk::Extent3D, level: u32) -> vk::Extent3D {
    let halve = |size: u32| size.checked_shr(level).unwrap_or(0).max(1);
    vk::Extent3D {
        width: halve(base.width),
        height: halve(base.height),
        depth: halve(base.depth),
    }
}

/// How many sparse blocks of `granularity` an `extent` touches.
pub fn blocks_in(extent: vk::Extent3D, granularity: vk::Extent3D) -> u64 {
    let axis = |size: u32, block: u32| u64::from(size.div_ceil(block.max(1)));
    axis(extent.width, granularity.width)
        * axis(extent.height, granularity.height)
        * axis(extent.depth, granularity.depth)
}

/// Checks an image bind at `offset` of `extent`, in a mip level of
/// `mip`, starts on a block of `granularity` and covers whole blocks or
/// reaches the level's edge.
pub fn check_block(
    granularity: vk::Extent3D,
    mip: vk::Extent3D,
    offset: vk::Offset3D,
    extent: vk::Extent3D,
) -> Result<(), SparseError> {
    let axes = [
        (offset.x, extent.width, granularity.width, mip.width),
        (offset.y, extent.height, granularity.height, mip.height),
        (offset.z, extent.depth, granularity.depth, mip.depth),
    ];
    for (start, size, block, edge) in axes {
        check_axis(start, size, block.max(1), edge)?;
    }
    Ok(())
}

fn check_axis(start: i32, size: u32, block: u32, edge: u32) -> Result<(), SparseError> {
    let Ok(start) = u32::try_from(start) else {
        return Err(SparseError::Invalid(
            "an image bind's offset isn't on a block",
        ));
    };
    if !start.is_multiple_of(block) {
        return Err(SparseError::Invalid(
            "an image bind's offset isn't on a block",
        ));
    }
    let end = start.saturating_add(size);
    if size == 0 || end > edge {
        return Err(SparseError::Invalid(
            "an image bind reaches past its mip level",
        ));
    }
    if !size.is_multiple_of(block) && end != edge {
        return Err(SparseError::Invalid(
            "an image bind's extent isn't whole blocks",
        ));
    }
    Ok(())
}
