//! Tests of features and capabilities as values.

use alloc::vec;
use alloc::vec::Vec;

use ash::vk;

use crate::capabilities::capability::{Capability, Feature, ResolvedFeatures};
use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::generated::CORE_FEATURE_MEMBERS;
use crate::capabilities::raw_features::core_from_bools;
use crate::capabilities::registry::feature_structs;

/// Every feature name the generated tables list.
fn listed() -> impl Iterator<Item = &'static str> {
    let members = feature_structs().flat_map(|info| info.members.iter());
    CORE_FEATURE_MEMBERS.iter().chain(members).copied()
}

#[test]
fn every_listed_name_makes_a_feature_of_that_name() {
    assert!(listed().count() > 400);
    for name in listed() {
        assert_eq!(Feature::new(name).name(), name);
    }
}

#[test]
#[should_panic(expected = "no generated feature struct has a member of this name")]
fn a_name_no_table_lists_makes_no_feature() {
    let misspelled = "rayQery";
    let _ = Feature::new(misspelled);
}

#[test]
fn a_feature_newer_than_the_tables_has_its_name_and_is_never_on() {
    let newer = Feature::newer_than_tables("presentModeFifoLatestReady");
    assert_eq!(newer.name(), "presentModeFifoLatestReady");
    let core = core_from_bools(&vec![vk::TRUE; CORE_FEATURE_MEMBERS.len()]);
    let structs = feature_structs().map(|info| (info.s_type, vec![vk::TRUE; info.members.len()]));
    let everything = FeatureSet::from_raw(core, structs);
    assert!(everything.has(Feature::new("rayQuery")));
    assert!(!everything.has(newer));
}

#[test]
#[should_panic(expected = "the generated tables list this feature now")]
fn a_listed_name_is_not_newer_than_the_tables() {
    let listed = "rayQuery";
    let _ = Feature::newer_than_tables(listed);
}

#[test]
fn a_feature_set_has_a_feature_when_it_is_on_by_name() {
    for info in feature_structs() {
        for (index, member) in info.members.iter().enumerate() {
            let mut bools = vec![vk::FALSE; info.members.len()];
            bools[index] = vk::TRUE;
            let core = vk::PhysicalDeviceFeatures::default();
            let features = FeatureSet::from_raw(core, [(info.s_type, bools)].into_iter());
            for name in listed() {
                let has = features.has(Feature::new(name));
                assert_eq!(has, features.is_on(name), "{member}: {name}");
            }
        }
    }
}

/// Checks that `features`, once resolved, have exactly what they have on
/// by name.
fn assert_resolves(features: &FeatureSet, all: &[Feature]) {
    let resolved = ResolvedFeatures::of(features);
    for feature in all {
        let on = features.is_on(feature.name());
        assert_eq!(resolved.has(*feature), on, "{}", feature.name());
    }
}

#[test]
fn resolved_features_answer_as_the_set_they_came_from() {
    let all: Vec<Feature> = listed().map(Feature::new).collect();
    let none = vk::PhysicalDeviceFeatures::default();
    assert_resolves(&FeatureSet::default(), &all);
    for index in 0..CORE_FEATURE_MEMBERS.len() {
        let mut bools = vec![vk::FALSE; CORE_FEATURE_MEMBERS.len()];
        bools[index] = vk::TRUE;
        let core = core_from_bools(&bools);
        assert_resolves(&FeatureSet::from_raw(core, core::iter::empty()), &all);
    }
    for info in feature_structs() {
        for index in 0..info.members.len() {
            let mut bools = vec![vk::FALSE; info.members.len()];
            bools[index] = vk::TRUE;
            let held = [(info.s_type, bools)].into_iter();
            assert_resolves(&FeatureSet::from_raw(none, held), &all);
        }
    }
}

#[test]
fn a_feature_newer_than_the_tables_never_resolves_as_on() {
    let core = core_from_bools(&vec![vk::TRUE; CORE_FEATURE_MEMBERS.len()]);
    let structs = feature_structs().map(|info| (info.s_type, vec![vk::TRUE; info.members.len()]));
    let everything = ResolvedFeatures::of(&FeatureSet::from_raw(core, structs));
    assert!(listed().all(|name| everything.has(Feature::new(name))));
    let newer = Feature::newer_than_tables("presentModeFifoLatestReady");
    assert!(!everything.has(newer));
    assert!(!ResolvedFeatures::of(&FeatureSet::default()).has(newer));
}

#[test]
fn a_capability_has_the_name_vulkan_gives_it() {
    let feature = Capability::from(Feature::new("rayQuery"));
    assert_eq!(feature, Capability::Feature(Feature::new("rayQuery")));
    assert_eq!(feature.name(), "rayQuery");
    let extension = Capability::Extension(ash::khr::ray_query::NAME);
    assert_eq!(extension.name(), "VK_KHR_ray_query");
}
