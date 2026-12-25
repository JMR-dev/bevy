//! Acceleration structures: bottom levels of triangles or boxes, top levels
//! of their instances, built, updated, compacted and copied on the device.

mod attached;
#[cfg(test)]
#[expect(unsafe_code, reason = "updates compacted structures")]
mod compacted_update_tests;
mod desc;
#[cfg(test)]
#[expect(unsafe_code, reason = "builds, copies and traces structures")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod first_rule_device_tests;
mod form;
mod generation;
#[cfg(test)]
mod generation_tests;
#[expect(unsafe_code, reason = "asks how large a build's memory must be")]
mod geometry;
#[cfg(test)]
#[expect(unsafe_code, reason = "traces what it built")]
mod input_device_tests;
#[expect(
    unsafe_code,
    reason = "creates, names and destroys acceleration structures"
)]
mod object;
#[cfg(test)]
#[expect(unsafe_code, reason = "records into lists that are never submitted")]
mod record_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records commands that are refused")]
mod refusal_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "rebuilds structures in place")]
mod release_device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "records into lists that are never submitted")]
mod retention_device_tests;
mod rules;
#[cfg(test)]
mod rules_edge_tests;
#[cfg(test)]
mod rules_tests;
mod serial;
#[cfg(test)]
#[expect(unsafe_code, reason = "records serialization and traces the copy")]
mod serial_device_tests;
#[cfg(test)]
mod serial_tests;
#[cfg(test)]
mod size_device_tests;
#[cfg(test)]
pub(crate) mod test_checks;
#[cfg(test)]
#[expect(unsafe_code, reason = "builds and traces the test scene")]
pub(crate) mod test_scene;

pub(crate) use self::attached::attached_micromaps;
pub use self::desc::{BufferSlice, BuildDesc, BuildMode, Geometry, Indices, Triangles};
pub(crate) use self::form::{check_update_forms, Form};
pub(crate) use self::generation::{Generation, Live};
pub(crate) use self::geometry::{build_info, sized_geometries, RawGeometries};
pub use self::geometry::{build_sizes, BuildSizes};
pub use self::object::AccelerationStructure;
pub(crate) use self::object::{accel_limits, functions, BuildRecord};
pub(crate) use self::rules::{check_address, check_compaction, check_scratch, check_update};
pub use self::rules::{
    instance, instance_bytes, AccelError, AccelLimits, BuiltState, Level, Shape,
};
pub use self::serial::{SerializedHeader, HEADER_SIZE, SERIAL_ALIGNMENT};
