//! Which H.264 parameter sets session parameters hold. Vulkan finds a
//! picture parameter set by its own ID and its sequence parameter set's.
//! No Vulkan calls.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use ash::vk::native::{StdVideoH264PictureParameterSet, StdVideoH264SequenceParameterSet};

use crate::commands::CommandError;

/// The IDs of the sets session parameters hold.
#[derive(Clone, Debug, Default)]
pub(super) struct H264SetIds {
    sps: Vec<u8>,
    /// Each picture parameter set's SPS ID and own ID.
    pps: Vec<(u8, u8)>,
}

impl H264SetIds {
    pub fn new(
        sps: &[StdVideoH264SequenceParameterSet],
        pps: &[StdVideoH264PictureParameterSet],
    ) -> Self {
        Self {
            sps: sps.iter().map(|set| set.seq_parameter_set_id).collect(),
            pps: pps
                .iter()
                .map(|set| (set.seq_parameter_set_id, set.pic_parameter_set_id))
                .collect(),
        }
    }

    /// Checks no two SPSs share an ID, nor two PPSs of one SPS.
    pub fn check_unique(&self) -> Result<(), CommandError> {
        if repeats(&self.sps) {
            return Err(CommandError::Invalid("no two SPSs have the same ID"));
        }
        if repeats(&self.pps) {
            return Err(CommandError::Invalid(
                "no two PPSs of one SPS have the same ID",
            ));
        }
        Ok(())
    }

    /// The SPS ID that finds the sets `sps_id` and `pps_id` name: `sps_id`
    /// itself or, for a PPS alone, the SPS it belongs to.
    pub fn sps_of(&self, sps_id: Option<u8>, pps_id: Option<u8>) -> Result<u8, CommandError> {
        match (sps_id, pps_id) {
            (None, None) => Err(CommandError::Invalid("encoded sets name at least one set")),
            (None, Some(pps)) => self.sps_of_lone(pps),
            (Some(sps), _) if !self.sps.contains(&sps) => {
                Err(CommandError::Invalid("the parameters hold the SPS"))
            }
            (Some(sps), Some(pps)) if !self.pps.contains(&(sps, pps)) => Err(MISSING_PPS),
            (Some(sps), _) => Ok(sps),
        }
    }

    fn sps_of_lone(&self, pps_id: u8) -> Result<u8, CommandError> {
        let mut owners = self
            .pps
            .iter()
            .filter(|&&(_, pps)| pps == pps_id)
            .map(|&(sps, _)| sps);
        let owner = owners.next().ok_or(MISSING_PPS)?;
        if owners.next().is_some() {
            return Err(CommandError::Invalid(
                "a PPS ID used with several SPSs is read with its SPS",
            ));
        }
        Ok(owner)
    }
}

/// Whether an ID is in `ids` more than once.
fn repeats<T: Copy + Ord>(ids: &[T]) -> bool {
    let mut seen = BTreeSet::new();
    ids.iter().any(|&id| !seen.insert(id))
}

const MISSING_PPS: CommandError =
    CommandError::Invalid("the parameters hold the PPS, for the SPS if one is named");

#[cfg(test)]
mod tests {
    use super::H264SetIds;
    use crate::commands::CommandError;

    /// SPS 1 with PPS 0 and 3, and SPS 2 with PPS 3.
    fn ids() -> H264SetIds {
        H264SetIds {
            sps: vec![1, 2],
            pps: vec![(1, 0), (1, 3), (2, 3)],
        }
    }

    fn refusal(sps_id: Option<u8>, pps_id: Option<u8>) -> &'static str {
        match ids().sps_of(sps_id, pps_id) {
            Err(CommandError::Invalid(reason)) => reason,
            other => panic!("{sps_id:?} {pps_id:?}: {other:?}"),
        }
    }

    #[test]
    fn sets_have_ids_of_their_own() {
        let no_sps_twice = "no two SPSs have the same ID";
        let no_pps_twice = "no two PPSs of one SPS have the same ID";
        assert!(ids().check_unique().is_ok());
        assert!(H264SetIds::default().check_unique().is_ok());
        for (sps, pps, expected) in [
            (vec![1, 2, 1], vec![], no_sps_twice),
            (vec![1, 2], vec![(1, 3), (2, 3), (1, 3)], no_pps_twice),
        ] {
            let repeated = H264SetIds { sps, pps };
            let checked = repeated.check_unique();
            assert!(
                matches!(checked, Err(CommandError::Invalid(why)) if why == expected),
                "{repeated:?}: {checked:?}"
            );
        }
    }

    #[test]
    fn held_sets_are_found_by_their_sps() {
        for (sps_id, pps_id, sps) in [
            (Some(2), None, 2),
            (Some(1), Some(3), 1),
            (Some(2), Some(3), 2),
            (None, Some(0), 1),
        ] {
            assert!(
                matches!(ids().sps_of(sps_id, pps_id), Ok(found) if found == sps),
                "{sps_id:?} {pps_id:?}"
            );
        }
    }

    #[test]
    fn sets_not_held_are_refused() {
        let missing_pps = "the parameters hold the PPS, for the SPS if one is named";
        assert_eq!(refusal(None, None), "encoded sets name at least one set");
        assert_eq!(refusal(Some(0), None), "the parameters hold the SPS");
        assert_eq!(refusal(Some(0), Some(0)), "the parameters hold the SPS");
        assert_eq!(refusal(Some(2), Some(0)), missing_pps);
        assert_eq!(refusal(None, Some(9)), missing_pps);
    }

    #[test]
    fn a_lone_pps_id_must_belong_to_one_sps() {
        assert_eq!(
            refusal(None, Some(3)),
            "a PPS ID used with several SPSs is read with its SPS"
        );
    }
}
