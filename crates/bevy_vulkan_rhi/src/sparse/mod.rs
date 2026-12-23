//! Sparse buffers and images: resources created without memory, bound a
//! page or block at a time on a queue that can bind sparse memory.

mod backing;
mod bind;
mod bind_desc;
#[cfg(test)]
mod device_tests;
mod resource;
mod rules;
#[cfg(test)]
mod rules_tests;
mod support;

pub(crate) use self::backing::Backing;
pub use self::backing::SparseMemory;
pub use self::bind_desc::{BlockBind, PageMemory, RangeBind, SparseBinds};
pub(crate) use self::rules::mip_extent;
pub use self::rules::{SparseError, SparseFeatures, SparseKind, SparseUse};
pub use self::support::{sparse_image_format_properties, SparseImageShape};
