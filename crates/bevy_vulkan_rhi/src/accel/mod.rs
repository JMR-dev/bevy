//! Acceleration structures: bottom levels of triangles or boxes, top levels
//! of their instances, built, updated, compacted and copied on the device.

mod attached;
#[cfg(test)]
mod compacted_update_tests;
mod desc;
#[cfg(test)]
mod device_tests;
mod form;
mod geometry;
mod object;
#[cfg(test)]
mod refusal_device_tests;
mod rules;
#[cfg(test)]
mod rules_tests;
mod serial;
#[cfg(test)]
mod serial_device_tests;
#[cfg(test)]
mod serial_tests;
#[cfg(test)]
mod size_device_tests;
#[cfg(test)]
pub(crate) mod test_scene;

pub(crate) use self::attached::attached_micromaps;
pub use self::desc::{BufferSlice, BuildDesc, BuildMode, Geometry, Indices, Triangles};
pub(crate) use self::form::{check_update_forms, Form};
pub(crate) use self::geometry::{build_info, raw_geometries};
pub use self::geometry::{build_sizes, BuildSizes};
pub use self::object::AccelerationStructure;
pub(crate) use self::object::{accel_limits, functions, BuildRecord};
pub(crate) use self::rules::{check_address, check_compaction, check_scratch, check_update};
pub use self::rules::{
    instance, instance_bytes, AccelError, AccelLimits, BuiltState, Level, Shape,
};
pub use self::serial::{SerializedHeader, HEADER_SIZE, SERIAL_ALIGNMENT};
