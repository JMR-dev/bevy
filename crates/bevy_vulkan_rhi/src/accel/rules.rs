//! Checks for acceleration structures and their builds, made before Vulkan
//! sees them, and instance packing. Pure: no Vulkan calls.

use alloc::vec::Vec;

use ash::vk;

use crate::capabilities::capability::Feature;

/// Why an acceleration structure, build or copy was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AccelError {
    /// `accelerationStructure` isn't enabled.
    #[error("VK_KHR_acceleration_structure isn't enabled")]
    NotEnabled,
    /// A flag needs a feature that isn't enabled.
    #[error("{0} isn't enabled")]
    FeatureNotEnabled(&'static str),
    /// The description breaks a rule.
    #[error("{0}")]
    Invalid(&'static str),
    /// A count is past the device's limit.
    #[error("{what} is {value}, past the device's {max}")]
    Limit {
        /// The limit.
        what: &'static str,
        /// The count.
        value: u64,
        /// The limit's value.
        max: u64,
    },
    /// An address isn't aligned as the device needs.
    #[error("{what} {value} isn't a multiple of {alignment}")]
    Unaligned {
        /// Which address.
        what: &'static str,
        /// The address.
        value: u64,
        /// What it must be a multiple of.
        alignment: u64,
    },
    /// A buffer is smaller than the build needs.
    #[error("{what} holds {size} bytes; the build needs {needed}")]
    TooSmall {
        /// Which buffer.
        what: &'static str,
        /// Its size.
        size: u64,
        /// What the build needs.
        needed: u64,
    },
}

/// Which level a structure is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Instances of bottom levels.
    Top,
    /// Triangles or boxes.
    Bottom,
}

/// One geometry's kind and primitive count: what checks and updates
/// compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// This many triangles.
    Triangles(u32),
    /// This many axis-aligned boxes.
    Aabbs(u32),
    /// This many instances.
    Instances(u32),
}

/// The device's acceleration structure limits.
#[derive(Clone, Copy, Debug)]
pub struct AccelLimits {
    /// `maxGeometryCount`.
    pub max_geometries: u64,
    /// `maxInstanceCount`.
    pub max_instances: u64,
    /// `maxPrimitiveCount`.
    pub max_primitives: u64,
    /// `minAccelerationStructureScratchOffsetAlignment`.
    pub scratch_alignment: u64,
}

/// What a structure was last built with, for updates and compaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltState {
    /// The build's flags.
    pub flags: vk::BuildAccelerationStructureFlagsKHR,
    /// Its geometries.
    pub shapes: Vec<Shape>,
}

/// The largest value a 24-bit instance field holds.
const MAX_24_BIT: u32 = (1 << 24) - 1;

/// Checks `shapes` suit a structure of `level` within `limits`.
pub fn check_shapes(
    level: Level,
    shapes: &[Shape],
    limits: &AccelLimits,
) -> Result<(), AccelError> {
    match level {
        Level::Top => check_top(shapes, limits),
        Level::Bottom => check_bottom(shapes, limits),
    }
}

fn check_top(shapes: &[Shape], limits: &AccelLimits) -> Result<(), AccelError> {
    let [Shape::Instances(count)] = shapes else {
        return Err(AccelError::Invalid(
            "a top level holds one instances geometry",
        ));
    };
    at_most("maxInstanceCount", u64::from(*count), limits.max_instances)
}

fn check_bottom(shapes: &[Shape], limits: &AccelLimits) -> Result<(), AccelError> {
    if shapes
        .iter()
        .any(|shape| matches!(shape, Shape::Instances(_)))
    {
        return Err(AccelError::Invalid("instances belong in a top level"));
    }
    let triangles = |shape: &Shape| matches!(shape, Shape::Triangles(_));
    let first_is_triangles = shapes.first().is_some_and(triangles);
    if shapes
        .iter()
        .any(|shape| triangles(shape) != first_is_triangles)
    {
        return Err(AccelError::Invalid(
            "a bottom level's geometries are all one kind",
        ));
    }
    let geometries = u64::try_from(shapes.len()).unwrap_or(u64::MAX);
    at_most("maxGeometryCount", geometries, limits.max_geometries)?;
    let primitives = shapes
        .iter()
        .map(|shape| u64::from(primitives(*shape)))
        .sum();
    at_most("maxPrimitiveCount", primitives, limits.max_primitives)
}

fn primitives(shape: Shape) -> u32 {
    match shape {
        Shape::Triangles(count) | Shape::Aabbs(count) | Shape::Instances(count) => count,
    }
}

fn at_most(what: &'static str, value: u64, max: u64) -> Result<(), AccelError> {
    if value <= max {
        Ok(())
    } else {
        Err(AccelError::Limit { what, value, max })
    }
}

/// Checks triangles' index type: none, 16 or 32 bits.
pub fn check_index_type(index_type: vk::IndexType) -> Result<(), AccelError> {
    match index_type {
        vk::IndexType::NONE_KHR | vk::IndexType::UINT16 | vk::IndexType::UINT32 => Ok(()),
        _ => Err(AccelError::Invalid(
            "triangles index with none, 16 or 32 bits",
        )),
    }
}

/// Checks an update with `flags` and `shapes` from a source last built
/// as `previous`: it must have allowed updates and keep both.
pub fn check_update(
    previous: Option<&BuiltState>,
    flags: vk::BuildAccelerationStructureFlagsKHR,
    shapes: &[Shape],
) -> Result<(), AccelError> {
    let previous = previous.ok_or(AccelError::Invalid("an update needs a built source"))?;
    if !previous
        .flags
        .contains(vk::BuildAccelerationStructureFlagsKHR::ALLOW_UPDATE)
    {
        return Err(AccelError::Invalid(
            "the source wasn't built with ALLOW_UPDATE",
        ));
    }
    if previous.flags != flags || previous.shapes != shapes {
        return Err(AccelError::Invalid(
            "an update keeps the build's flags and counts",
        ));
    }
    Ok(())
}

/// Checks a compacting copy from a source last built as `previous`.
pub fn check_compaction(previous: Option<&BuiltState>) -> Result<(), AccelError> {
    let previous = previous.ok_or(AccelError::Invalid("compaction needs a built source"))?;
    if previous
        .flags
        .contains(vk::BuildAccelerationStructureFlagsKHR::ALLOW_COMPACTION)
    {
        Ok(())
    } else {
        Err(AccelError::Invalid(
            "the source wasn't built with ALLOW_COMPACTION",
        ))
    }
}

/// Checks scratch memory at `address` of `size` bytes is aligned and
/// holds the `needed` bytes.
pub fn check_scratch(
    address: u64,
    size: u64,
    needed: u64,
    alignment: u64,
) -> Result<(), AccelError> {
    check_address("scratch address", address, alignment)?;
    if size < needed {
        return Err(AccelError::TooSmall {
            what: "scratch",
            size,
            needed,
        });
    }
    Ok(())
}

/// Checks an input `address` is a multiple of `alignment`.
pub fn check_address(what: &'static str, address: u64, alignment: u64) -> Result<(), AccelError> {
    if alignment == 0 || address.is_multiple_of(alignment) {
        Ok(())
    } else {
        Err(AccelError::Unaligned {
            what,
            value: address,
            alignment,
        })
    }
}

/// Checks a `stride` is a multiple of `alignment` that fits 32 bits.
pub(crate) fn check_stride(
    what: &'static str,
    stride: u64,
    alignment: u64,
) -> Result<(), AccelError> {
    check_address(what, stride, alignment)?;
    at_most(what, stride, u64::from(u32::MAX))
}

/// What the strides and the addresses of vertices in a format are
/// multiples of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VertexAlignment {
    pub stride: u64,
    pub address: u64,
}

/// Runs of formats, as Vulkan numbers them, whose components have one
/// size. A packed format's components aren't whole bytes, so its strides
/// go unconstrained, and its addresses align to the whole format.
const VERTEX_ALIGNMENTS: [(vk::Format, vk::Format, VertexAlignment); 6] = [
    packed(
        vk::Format::R4G4B4A4_UNORM_PACK16,
        vk::Format::A1R5G5B5_UNORM_PACK16,
        2,
    ),
    packed(
        vk::Format::A8B8G8R8_UNORM_PACK32,
        vk::Format::A2B10G10R10_SINT_PACK32,
        4,
    ),
    plain(vk::Format::R16_UNORM, vk::Format::R16G16B16A16_SFLOAT, 2),
    plain(vk::Format::R32_UINT, vk::Format::R32G32B32A32_SFLOAT, 4),
    plain(vk::Format::R64_UINT, vk::Format::R64G64B64A64_SFLOAT, 8),
    packed(
        vk::Format::B10G11R11_UFLOAT_PACK32,
        vk::Format::E5B9G9R9_UFLOAT_PACK32,
        4,
    ),
];

const fn plain(
    first: vk::Format,
    last: vk::Format,
    component: u64,
) -> (vk::Format, vk::Format, VertexAlignment) {
    let alignment = VertexAlignment {
        stride: component,
        address: component,
    };
    (first, last, alignment)
}

const fn packed(
    first: vk::Format,
    last: vk::Format,
    size: u64,
) -> (vk::Format, vk::Format, VertexAlignment) {
    let alignment = VertexAlignment {
        stride: 1,
        address: size,
    };
    (first, last, alignment)
}

/// What vertices in `format` align to; one byte for formats of bytes.
pub(crate) fn vertex_alignment(format: vk::Format) -> VertexAlignment {
    let bytes = VertexAlignment {
        stride: 1,
        address: 1,
    };
    VERTEX_ALIGNMENTS
        .iter()
        .find(|(first, last, _)| (*first..=*last).contains(&format))
        .map_or(bytes, |&(_, _, alignment)| alignment)
}

/// Checks build `flags` are ones builds here can use, and agree.
pub(crate) fn check_build_flags(
    flags: vk::BuildAccelerationStructureFlagsKHR,
) -> Result<(), AccelError> {
    use vk::BuildAccelerationStructureFlagsKHR as F;
    let known = F::ALLOW_UPDATE
        | F::ALLOW_COMPACTION
        | F::PREFER_FAST_TRACE
        | F::PREFER_FAST_BUILD
        | F::LOW_MEMORY
        | F::ALLOW_DATA_ACCESS
        | F::ALLOW_OPACITY_MICROMAP_UPDATE_EXT
        | F::ALLOW_DISABLE_OPACITY_MICROMAPS_EXT
        | F::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT;
    if !known.contains(flags) {
        return Err(AccelError::Invalid("build flags are ones known here"));
    }
    let exclusive = [
        F::PREFER_FAST_TRACE | F::PREFER_FAST_BUILD,
        F::ALLOW_OPACITY_MICROMAP_UPDATE_EXT | F::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT,
    ];
    if exclusive.iter().any(|pair| flags.contains(*pair)) {
        return Err(AccelError::Invalid(
            "build flags don't contradict each other",
        ));
    }
    Ok(())
}

/// Checks one geometry's `flags` are defined ones.
pub(crate) fn check_geometry_flags(flags: vk::GeometryFlagsKHR) -> Result<(), AccelError> {
    let known =
        vk::GeometryFlagsKHR::OPAQUE | vk::GeometryFlagsKHR::NO_DUPLICATE_ANY_HIT_INVOCATION;
    if !known.contains(flags) {
        return Err(AccelError::Invalid("geometry flags are ones known here"));
    }
    Ok(())
}

/// The features build `flags` need, in a fixed order.
pub fn build_flag_features(flags: vk::BuildAccelerationStructureFlagsKHR) -> Vec<Feature> {
    use vk::BuildAccelerationStructureFlagsKHR as F;
    let needs = [
        (F::ALLOW_DATA_ACCESS, Feature::RAY_TRACING_POSITION_FETCH),
        (
            F::ALLOW_OPACITY_MICROMAP_UPDATE_EXT
                | F::ALLOW_DISABLE_OPACITY_MICROMAPS_EXT
                | F::ALLOW_OPACITY_MICROMAP_DATA_UPDATE_EXT,
            Feature::MICROMAP,
        ),
    ];
    needs
        .iter()
        .filter(|(bits, _)| flags.intersects(*bits))
        .map(|&(_, feature)| feature)
        .collect()
}

/// Packs one instance of the bottom level at `reference`, transformed by
/// the row-major 3x4 `transform`.
pub fn instance(
    transform: [[f32; 4]; 3],
    (custom_index, mask): (u32, u8),
    (sbt_offset, flags): (u32, vk::GeometryInstanceFlagsKHR),
    reference: vk::DeviceAddress,
) -> Result<vk::AccelerationStructureInstanceKHR, AccelError> {
    let field =
        |what, value: u32| at_most(what, u64::from(value), u64::from(MAX_24_BIT)).map(|()| value);
    let custom_index = field("instance custom index", custom_index)?;
    let sbt_offset = field("instance shader binding table offset", sbt_offset)?;
    let flags = u8::try_from(flags.as_raw())
        .map_err(|_| AccelError::Invalid("instance flags fit in 8 bits"))?;
    let mut matrix = [0.0; 12];
    for (row, values) in transform.iter().enumerate() {
        matrix[row * 4..row * 4 + 4].copy_from_slice(values);
    }
    Ok(vk::AccelerationStructureInstanceKHR {
        transform: vk::TransformMatrixKHR { matrix },
        instance_custom_index_and_mask: vk::Packed24_8::new(custom_index, mask),
        instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(
            sbt_offset, flags,
        ),
        acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
            device_handle: reference,
        },
    })
}

/// The bytes of `instance` as an instances geometry holds them.
#[expect(unsafe_code, reason = "reads a union of two 64-bit values")]
pub fn instance_bytes(instance: &vk::AccelerationStructureInstanceKHR) -> [u8; 64] {
    let mut bytes = [0_u8; 64];
    for (index, value) in instance.transform.matrix.iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let packed = |field: vk::Packed24_8| field.low_24() | u32::from(field.high_8()) << 24;
    let custom = packed(instance.instance_custom_index_and_mask);
    let sbt = packed(instance.instance_shader_binding_table_record_offset_and_flags);
    bytes[48..52].copy_from_slice(&custom.to_le_bytes());
    bytes[52..56].copy_from_slice(&sbt.to_le_bytes());
    // SAFETY: both of the union's members are 64-bit values, so either
    // reads any initialized reference.
    let reference = unsafe { instance.acceleration_structure_reference.device_handle };
    bytes[56..64].copy_from_slice(&reference.to_le_bytes());
    bytes
}
