//! Features and extensions as values, so that a device is only asked for
//! names the generated tables have.

use alloc::vec::Vec;
use core::ffi::CStr;

use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::generated::{CORE_FEATURE_MEMBERS, FEATURE_STRUCT_TABLES};

/// The slot of a feature the generated tables lack, which is past every
/// slot [`ResolvedFeatures`] keeps.
const NO_SLOT: usize = usize::MAX;

/// A device feature, by the name of its `VkBool32` member. A core
/// version's struct and the struct it absorbed have members of one name,
/// which are one feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Feature {
    name: &'static str,
    /// Where [`ResolvedFeatures`] keeps whether it is on.
    slot: usize,
}

impl Feature {
    /// The feature whose member is called `name`, as in `rayQuery`. A
    /// constant made of a name the generated tables lack, as those in
    /// [`super::feature_names`] are made, stops the crate from building.
    /// `cargo check` reports it only where another constant uses that one.
    /// Outside a constant, such a name panics.
    pub(crate) const fn new(name: &'static str) -> Self {
        match slot_of(name) {
            Some(slot) => Self { name, slot },
            None => panic!("no generated feature struct has a member of this name"),
        }
    }

    /// A feature of an extension newer than the generated tables, which no
    /// device here has on. A rule may name one to refuse what needs it.
    /// Fails like [`Self::new`] once the tables list `name`.
    pub(crate) const fn newer_than_tables(name: &'static str) -> Self {
        assert!(
            slot_of(name).is_none(),
            "the generated tables list this feature now"
        );
        Self {
            name,
            slot: NO_SLOT,
        }
    }

    /// The member's name, as Vulkan spells it.
    pub(crate) const fn name(self) -> &'static str {
        self.name
    }
}

/// A feature or a device extension: what a rule needs a device to have on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capability {
    Feature(Feature),
    /// By the name ash gives it, such as `ash::khr::swapchain::NAME`.
    Extension(&'static CStr),
}

impl Capability {
    /// Its name, as Vulkan spells it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Feature(feature) => feature.name(),
            Self::Extension(name) => name.to_str().unwrap_or("an extension"),
        }
    }
}

impl From<Feature> for Capability {
    fn from(feature: Feature) -> Self {
        Self::Feature(feature)
    }
}

/// Which features are on, looked up by name once, so that asking for a
/// [`Feature`] while recording compares no strings.
#[derive(Clone, Debug)]
pub(crate) struct ResolvedFeatures {
    /// Whether the feature of each slot is on. Slots past the end are off.
    on: Vec<bool>,
}

impl ResolvedFeatures {
    /// The features `features` has on.
    pub(crate) fn of(features: &FeatureSet) -> Self {
        let mut on = Vec::new();
        for name in features.names_on() {
            let slot =
                slot_of(name).expect("a FeatureSet only holds members of the generated tables");
            if on.len() <= slot {
                on.resize(slot + 1, false);
            }
            on[slot] = true;
        }
        Self { on }
    }

    /// Whether `feature` is on.
    pub(crate) fn has(&self, feature: Feature) -> bool {
        self.on.get(feature.slot).is_some_and(|on| *on)
    }
}

/// The slot of the feature called `name`: the place of the first member of
/// that name among the core features' and then each generated struct's, if
/// there is one. The loops count by hand because iterators don't run in
/// constants.
const fn slot_of(name: &str) -> Option<usize> {
    if let Some(place) = place_in(CORE_FEATURE_MEMBERS, name) {
        return Some(place);
    }
    let mut before = CORE_FEATURE_MEMBERS.len();
    let mut table = 0;
    while table < FEATURE_STRUCT_TABLES.len() {
        let structs = FEATURE_STRUCT_TABLES[table];
        let mut index = 0;
        while index < structs.len() {
            let members = structs[index].members;
            if let Some(place) = place_in(members, name) {
                return Some(before + place);
            }
            before += members.len();
            index += 1;
        }
        table += 1;
    }
    None
}

const fn place_in(members: &[&str], name: &str) -> Option<usize> {
    let mut index = 0;
    while index < members.len() {
        if is_same(members[index], name) {
            return Some(index);
        }
        index += 1;
    }
    None
}

const fn is_same(first: &str, second: &str) -> bool {
    let (first, second) = (first.as_bytes(), second.as_bytes());
    if first.len() != second.len() {
        return false;
    }
    let mut index = 0;
    while index < first.len() {
        if first[index] != second[index] {
            return false;
        }
        index += 1;
    }
    true
}
