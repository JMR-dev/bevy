//! What a structure's contents read outside its own memory.

use alloc::sync::Arc;
use alloc::vec::Vec;

use super::{attached_micromaps, AccelerationStructure, BuildDesc};
use crate::micromap::Micromap;

/// The bottom levels and micromaps that one build, copy or deserialization
/// leaves a structure reading. It never changes, so whatever needs them
/// alive shares it.
#[derive(Debug)]
pub(crate) struct Generation {
    bottom_levels: Vec<Arc<AccelerationStructure>>,
    micromaps: Vec<Arc<Micromap>>,
}

impl Generation {
    /// All that `build` names.
    pub(crate) fn named_by(build: &BuildDesc<'_>) -> Self {
        Self {
            micromaps: attached_micromaps(build.geometries).cloned().collect(),
            ..Self::of_bottom_levels(build.bottom_levels)
        }
    }

    /// `bottom_levels`, and no micromaps.
    pub(crate) fn of_bottom_levels(bottom_levels: &[&Arc<AccelerationStructure>]) -> Self {
        Self {
            bottom_levels: bottom_levels.iter().copied().cloned().collect(),
            micromaps: Vec::new(),
        }
    }

    /// Whether it holds nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.bottom_levels.is_empty() && self.micromaps.is_empty()
    }
}
