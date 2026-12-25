//! Sparse buffers and images: resources created without memory, bound a
//! page or block at a time on a queue that can bind sparse memory.

mod backing;
#[expect(unsafe_code, reason = "binds memory to sparse resources")]
mod bind;
mod bind_desc;
#[cfg(test)]
#[expect(unsafe_code, reason = "binds and uses sparse resources")]
mod device_tests;
#[cfg(test)]
#[expect(unsafe_code, reason = "submits and binds with nothing to synchronize")]
mod order_tests;
#[expect(unsafe_code, reason = "creates sparse buffers and images")]
mod resource;
#[cfg(test)]
mod rule_device_tests;
mod rules;
#[cfg(test)]
mod rules_tests;
mod space;
#[expect(
    unsafe_code,
    reason = "queries what the device offers sparse resources"
)]
mod support;

pub(crate) use self::backing::Backing;
pub use self::backing::SparseMemory;
pub use self::bind_desc::{BlockBind, PageMemory, RangeBind, SparseBinds};
pub(crate) use self::rules::mip_extent;
pub use self::rules::{SparseError, SparseFeatures, SparseKind, SparseUse};
pub(crate) use self::space::SparseSpace;
pub use self::support::{sparse_image_format_properties, SparseImageShape};
