//! What a structure's contents read outside its own memory, and which of
//! it the GPU may still read.

use alloc::sync::Arc;
use alloc::vec::Vec;

use super::{attached_micromaps, AccelerationStructure, BuildDesc};
use crate::commands::Completion;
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

/// Contents that a submission wrote. `C` tells how far its timeline has
/// come, and its address names the timeline.
#[derive(Debug)]
pub(crate) struct Live<C = Completion, G = Generation> {
    pub(super) completion: Arc<C>,
    pub(super) value: u64,
    pub(super) generation: Arc<G>,
}

impl<C, G> Live<C, G> {
    /// `generation`, written by the submission that brings the timeline of
    /// `completion` to `value`.
    pub(crate) fn new(completion: &Arc<C>, value: u64, generation: Arc<G>) -> Self {
        Self {
            completion: completion.clone(),
            value,
            generation,
        }
    }

    /// Whether both are the same submission's write of the same contents.
    /// Submissions can share a generation, so that alone doesn't tell.
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.completion, &other.completion)
            && self.value == other.value
            && Arc::ptr_eq(&self.generation, &other.generation)
    }
}

impl<C, G> Clone for Live<C, G> {
    fn clone(&self) -> Self {
        Self {
            completion: self.completion.clone(),
            value: self.value,
            generation: self.generation.clone(),
        }
    }
}

/// The contents of one structure that the GPU may still read.
#[derive(Debug)]
pub(crate) struct LiveGenerations<C = Completion, G = Generation>(Vec<Live<C, G>>);

impl<C, G> LiveGenerations<C, G> {
    /// The entries that a submission about to be made on the timeline of
    /// `completion` replaces: those of earlier ones there, and those of
    /// other timelines that have `reached` them. An unfinished one may as
    /// well come after this one, and so may one whose timeline can't tell.
    pub(super) fn replaced_on(
        &self,
        completion: &Arc<C>,
        reached: impl Fn(&C) -> Option<u64>,
    ) -> Vec<Live<C, G>> {
        let is_replaced = |live: &&Live<C, G>| {
            Arc::ptr_eq(&live.completion, completion)
                || reached(&live.completion).is_some_and(|value| value >= live.value)
        };
        self.0.iter().filter(is_replaced).cloned().collect()
    }

    /// Swaps exactly the entries `replaced` for `written`. Another timeline
    /// may have removed some of them already.
    pub(super) fn replace(&mut self, replaced: &[Live<C, G>], written: Live<C, G>) {
        self.0
            .retain(|live| !replaced.iter().any(|gone| gone.is(live)));
        self.0.push(written);
    }
}

impl<C, G> Default for LiveGenerations<C, G> {
    fn default() -> Self {
        Self(Vec::new())
    }
}
