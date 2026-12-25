//! Pure assignment of queue roles to queue families and indices, kept free of
//! Vulkan calls so it can be unit tested.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cmp::Reverse;

use ash::vk;

use crate::device_selection::Presentation;

/// What a queue is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum QueueRole {
    /// Rendering, and presenting when the device presents.
    Graphics,
    /// Compute work that runs beside rendering.
    AsyncCompute,
    /// Copies, on a DMA queue where the device has one.
    Transfer,
    /// Sparse memory binding.
    SparseBinding,
    /// Video decoding.
    VideoDecode,
    /// Video encoding.
    VideoEncode,
    /// NVIDIA optical flow.
    OpticalFlow,
}

/// What a queue family offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueFamily {
    /// Its capabilities.
    pub flags: vk::QueueFlags,
    /// How many queues it has.
    pub count: u32,
    /// Whether it can present to the target surface.
    pub can_present: bool,
}

/// One queue: a family and an index within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct QueueSlot {
    /// The queue family index.
    pub family: u32,
    /// The queue index within the family.
    pub index: u32,
}

/// Which queue serves each requested role.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueAssignment {
    roles: BTreeMap<QueueRole, QueueSlot>,
}

/// Why queues couldn't be assigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum QueueSelectionError {
    /// No queue family can serve the role.
    #[error("no queue family supports the {0:?} role")]
    NoFamilyFor(QueueRole),
}

/// Capabilities that make a family more than a transfer queue. A role prefers
/// the family with the fewest of these beyond the one it needs.
const SPECIALTIES: vk::QueueFlags = vk::QueueFlags::from_raw(
    vk::QueueFlags::GRAPHICS.as_raw()
        | vk::QueueFlags::COMPUTE.as_raw()
        | vk::QueueFlags::VIDEO_DECODE_KHR.as_raw()
        | vk::QueueFlags::VIDEO_ENCODE_KHR.as_raw()
        | vk::QueueFlags::OPTICAL_FLOW_NV.as_raw(),
);

impl QueueRole {
    fn capability(self) -> vk::QueueFlags {
        match self {
            Self::Graphics => vk::QueueFlags::GRAPHICS,
            Self::AsyncCompute => vk::QueueFlags::COMPUTE,
            Self::Transfer => vk::QueueFlags::TRANSFER,
            Self::SparseBinding => vk::QueueFlags::SPARSE_BINDING,
            Self::VideoDecode => vk::QueueFlags::VIDEO_DECODE_KHR,
            Self::VideoEncode => vk::QueueFlags::VIDEO_ENCODE_KHR,
            Self::OpticalFlow => vk::QueueFlags::OPTICAL_FLOW_NV,
        }
    }
}

impl QueueAssignment {
    /// The queue serving `role`, if it was requested.
    pub fn slot(&self, role: QueueRole) -> Option<QueueSlot> {
        self.roles.get(&role).copied()
    }

    /// Every distinct queue in use, in (family, index) order, which is also the
    /// order their locks must be taken in.
    pub fn slots(&self) -> Vec<QueueSlot> {
        let mut slots: Vec<QueueSlot> = self.roles.values().copied().collect();
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    /// How many queues to create in each family, as (family, count) pairs.
    pub fn queue_counts(&self) -> Vec<(u32, u32)> {
        let mut counts: BTreeMap<u32, u32> = BTreeMap::new();
        for slot in self.roles.values() {
            let count = counts.entry(slot.family).or_default();
            *count = (*count).max(slot.index + 1);
        }
        counts.into_iter().collect()
    }

    /// The least-used queue in `family`; a tie goes to the highest index, which
    /// keeps shared work off the graphics queue (index 0 of its family).
    fn least_loaded(&self, family: u32) -> Option<QueueSlot> {
        self.slots()
            .into_iter()
            .filter(|slot| slot.family == family)
            .min_by_key(|slot| {
                let load = self.roles.values().filter(|used| *used == slot).count();
                (load, Reverse(slot.index))
            })
    }
}

/// Assigns each of `roles` a queue: in the most specialized family that serves
/// it, on a queue of its own while the family has one spare, else sharing.
pub fn select_queues(
    families: &[QueueFamily],
    roles: &[QueueRole],
    presentation: Presentation,
) -> Result<QueueAssignment, QueueSelectionError> {
    let mut roles = roles.to_vec();
    roles.sort_unstable();
    roles.dedup();
    let mut assignment = QueueAssignment::default();
    let mut used: BTreeMap<u32, u32> = BTreeMap::new();
    for role in roles {
        let family = best_family(families, role, presentation, &used)
            .ok_or(QueueSelectionError::NoFamilyFor(role))?;
        let used_in_family = used.entry(family).or_default();
        let slot = if *used_in_family < families[family as usize].count {
            *used_in_family += 1;
            QueueSlot {
                family,
                index: *used_in_family - 1,
            }
        } else {
            assignment
                .least_loaded(family)
                .expect("a full family already has assigned queues")
        };
        assignment.roles.insert(role, slot);
    }
    Ok(assignment)
}

/// Families that serve `role`, preferring one with a spare queue, then the
/// fewest other specialties, then the lowest index.
fn best_family(
    families: &[QueueFamily],
    role: QueueRole,
    presentation: Presentation,
    used: &BTreeMap<u32, u32>,
) -> Option<u32> {
    let needed = role.capability();
    (0_u32..)
        .zip(families)
        .filter(|(_, family)| serves(family, role, presentation))
        .min_by_key(|(index, family)| {
            let full = used.get(index).copied().unwrap_or(0) >= family.count;
            let extras = (family.flags & SPECIALTIES & !needed).as_raw().count_ones();
            (full, extras, *index)
        })
        .map(|(index, _)| index)
}

fn serves(family: &QueueFamily, role: QueueRole, presentation: Presentation) -> bool {
    if family.count == 0 {
        return false;
    }
    let needed = role.capability();
    // Graphics and compute queues support transfers whether or not they say so.
    let supports = family.flags.contains(needed)
        || (needed == vk::QueueFlags::TRANSFER
            && family
                .flags
                .intersects(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE));
    let presents = role != QueueRole::Graphics
        || presentation == Presentation::NotNeeded
        || family.can_present;
    supports && presents
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;
    use crate::device_selection::Presentation;

    const GCTS: vk::QueueFlags = vk::QueueFlags::from_raw(0b1111);
    const TS: vk::QueueFlags = vk::QueueFlags::from_raw(0b1100);
    const CTS: vk::QueueFlags = vk::QueueFlags::from_raw(0b1110);

    fn family(flags: vk::QueueFlags, count: u32, can_present: bool) -> QueueFamily {
        QueueFamily {
            flags,
            count,
            can_present,
        }
    }

    /// NVIDIA RTX 4070 Laptop, driver 620.85.
    fn nvidia() -> Vec<QueueFamily> {
        vec![
            family(GCTS, 16, true),
            family(TS, 2, false),
            family(CTS, 8, true),
            family(TS | vk::QueueFlags::VIDEO_DECODE_KHR, 1, false),
            family(TS | vk::QueueFlags::VIDEO_ENCODE_KHR, 1, false),
            family(TS | vk::QueueFlags::OPTICAL_FLOW_NV, 1, false),
        ]
    }

    /// lavapipe, Mesa 26.3.2.
    fn lavapipe() -> Vec<QueueFamily> {
        vec![family(GCTS, 2, true)]
    }

    fn slot(family: u32, index: u32) -> QueueSlot {
        QueueSlot { family, index }
    }

    #[test]
    fn gives_each_role_its_most_specialized_family_on_nvidia() {
        let all = [
            QueueRole::Graphics,
            QueueRole::AsyncCompute,
            QueueRole::Transfer,
            QueueRole::SparseBinding,
            QueueRole::VideoDecode,
            QueueRole::VideoEncode,
            QueueRole::OpticalFlow,
        ];
        let assigned = select_queues(&nvidia(), &all, Presentation::Required).unwrap();
        assert_eq!(assigned.slot(QueueRole::Graphics), Some(slot(0, 0)));
        assert_eq!(assigned.slot(QueueRole::AsyncCompute), Some(slot(2, 0)));
        assert_eq!(assigned.slot(QueueRole::Transfer), Some(slot(1, 0)));
        assert_eq!(assigned.slot(QueueRole::SparseBinding), Some(slot(1, 1)));
        assert_eq!(assigned.slot(QueueRole::VideoDecode), Some(slot(3, 0)));
        assert_eq!(assigned.slot(QueueRole::VideoEncode), Some(slot(4, 0)));
        assert_eq!(assigned.slot(QueueRole::OpticalFlow), Some(slot(5, 0)));
        assert_eq!(
            assigned.queue_counts(),
            vec![(0, 1), (1, 2), (2, 1), (3, 1), (4, 1), (5, 1)]
        );
    }

    #[test]
    fn shares_the_least_loaded_queue_when_a_family_runs_out_on_lavapipe() {
        let roles = [
            QueueRole::Graphics,
            QueueRole::AsyncCompute,
            QueueRole::Transfer,
        ];
        let assigned = select_queues(&lavapipe(), &roles, Presentation::Required).unwrap();
        assert_eq!(assigned.slot(QueueRole::Graphics), Some(slot(0, 0)));
        assert_eq!(assigned.slot(QueueRole::AsyncCompute), Some(slot(0, 1)));
        assert_eq!(
            assigned.slot(QueueRole::Transfer),
            Some(slot(0, 1)),
            "a tie goes to the queue that isn't graphics"
        );
        assert_eq!(assigned.queue_counts(), vec![(0, 2)]);
        assert_eq!(assigned.slots(), vec![slot(0, 0), slot(0, 1)]);
    }

    #[test]
    fn leaves_out_roles_that_were_not_requested() {
        let assigned =
            select_queues(&nvidia(), &[QueueRole::Graphics], Presentation::NotNeeded).unwrap();
        assert_eq!(assigned.slot(QueueRole::Transfer), None);
        assert_eq!(assigned.queue_counts(), vec![(0, 1)]);
    }

    #[test]
    fn presenting_needs_a_graphics_family_that_can_present() {
        let families = vec![family(GCTS, 1, false), family(CTS, 1, true)];
        assert_eq!(
            select_queues(&families, &[QueueRole::Graphics], Presentation::Required).unwrap_err(),
            QueueSelectionError::NoFamilyFor(QueueRole::Graphics)
        );
        assert!(select_queues(&families, &[QueueRole::Graphics], Presentation::NotNeeded).is_ok());
    }

    #[test]
    fn a_family_without_queues_serves_no_role() {
        let families = [
            family(GCTS, 1, true),
            family(TS | vk::QueueFlags::VIDEO_DECODE_KHR, 0, false),
        ];
        let roles = [QueueRole::Graphics, QueueRole::VideoDecode];
        assert_eq!(
            select_queues(&families, &roles, Presentation::NotNeeded),
            Err(QueueSelectionError::NoFamilyFor(QueueRole::VideoDecode))
        );
        let roles = [QueueRole::Graphics, QueueRole::Transfer];
        let assigned = select_queues(&families, &roles, Presentation::NotNeeded).unwrap();
        assert_eq!(assigned.slot(QueueRole::Transfer), Some(slot(0, 0)));
    }

    #[test]
    fn one_queue_that_names_no_transfers_serves_every_role() {
        let general = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
        let families = [family(general, 1, true)];
        let roles = [
            QueueRole::Graphics,
            QueueRole::AsyncCompute,
            QueueRole::Transfer,
        ];
        let assigned = select_queues(&families, &roles, Presentation::Required).unwrap();
        for role in roles {
            assert_eq!(assigned.slot(role), Some(slot(0, 0)), "{role:?}");
        }
        assert_eq!(assigned.queue_counts(), vec![(0, 1)]);
        assert_eq!(assigned.slots(), vec![slot(0, 0)]);
    }

    #[test]
    fn reports_a_role_no_family_supports() {
        let roles = [QueueRole::Graphics, QueueRole::VideoDecode];
        assert_eq!(
            select_queues(&lavapipe(), &roles, Presentation::Required).unwrap_err(),
            QueueSelectionError::NoFamilyFor(QueueRole::VideoDecode)
        );
    }
}
