//! What a feature set answers when asked for a feature by its name, and
//! the names and feature sets that the tests of lookups share.

use alloc::vec;
use alloc::vec::Vec;

use ash::vk;

use crate::capabilities::feature_set::FeatureSet;
use crate::capabilities::generated::CORE_FEATURE_MEMBERS;
use crate::capabilities::raw_features::core_from_bools;
use crate::capabilities::registry::feature_structs;

/// Every feature name the generated tables list.
pub(crate) fn listed() -> impl Iterator<Item = &'static str> {
    let members = feature_structs().flat_map(|info| info.members.iter());
    CORE_FEATURE_MEMBERS.iter().chain(members).copied()
}

/// `count` members, all off but the one at `index`.
pub(super) fn only(index: usize, count: usize) -> Vec<vk::Bool32> {
    let mut bools = vec![vk::FALSE; count];
    bools[index] = vk::TRUE;
    bools
}

/// A set with every core feature and every member of every struct on.
pub(super) fn everything() -> FeatureSet {
    let core = core_from_bools(&vec![vk::TRUE; CORE_FEATURE_MEMBERS.len()]);
    let structs = feature_structs().map(|info| (info.s_type, vec![vk::TRUE; info.members.len()]));
    FeatureSet::from_raw(core, structs)
}

/// A set with only the features called `names` on: core ones in the core
/// features, and each other in the first struct the tables list it in.
pub(super) fn named(names: &[&str]) -> FeatureSet {
    let mut features = FeatureSet::default();
    for name in names {
        let place = |members: &[&str]| members.iter().position(|member| member == name);
        let one = if let Some(index) = place(CORE_FEATURE_MEMBERS) {
            let core = core_from_bools(&only(index, CORE_FEATURE_MEMBERS.len()));
            FeatureSet::from_raw(core, core::iter::empty())
        } else {
            let (info, index) = feature_structs()
                .find_map(|info| Some((info, place(info.members)?)))
                .unwrap_or_else(|| panic!("{name} is not a feature"));
            let bools = only(index, info.members.len());
            let core = vk::PhysicalDeviceFeatures::default();
            FeatureSet::from_raw(core, [(info.s_type, bools)].into_iter())
        };
        features.union_with(&one);
    }
    features
}

#[test]
fn each_core_feature_is_on_by_its_own_name_only() {
    for (index, member) in CORE_FEATURE_MEMBERS.iter().enumerate() {
        let core = core_from_bools(&only(index, CORE_FEATURE_MEMBERS.len()));
        let features = FeatureSet::from_raw(core, core::iter::empty());
        for other in CORE_FEATURE_MEMBERS {
            assert_eq!(features.is_on(other), other == member, "{member}: {other}");
        }
    }
}

#[test]
fn each_member_of_each_struct_is_on_by_its_own_name_only() {
    let core = vk::PhysicalDeviceFeatures::default();
    for info in feature_structs() {
        for (index, member) in info.members.iter().enumerate() {
            let bools = only(index, info.members.len());
            let features = FeatureSet::from_raw(core, [(info.s_type, bools)].into_iter());
            for other in info.members {
                let on = features.is_on(other);
                assert_eq!(on, other == member, "{}: {member}: {other}", info.name);
            }
            assert!(!features.is_on("robustBufferAccess"), "{}", info.name);
        }
    }
}

#[test]
fn a_feature_that_several_structs_have_is_on_in_any_of_them() {
    let mut own = FeatureSet::default();
    own.enable(|f: vk::PhysicalDeviceMultiviewFeatures| f.multiview(true));
    let mut version = FeatureSet::default();
    version.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
    assert!(own.is_on("multiview"));
    assert!(version.is_on("multiview"));

    // The older extension's feature has the name of the one that replaced it.
    let mut older = FeatureSet::default();
    older.enable(|f: vk::PhysicalDeviceBufferDeviceAddressFeaturesEXT| {
        f.buffer_device_address(true)
    });
    assert!(older.is_on("bufferDeviceAddress"));
}

#[test]
fn a_feature_is_off_unless_a_struct_holds_it_on() {
    let mut features = FeatureSet::default();
    assert!(!features.is_on("shaderDrawParameters"));
    features.enable(|f: vk::PhysicalDeviceShaderDrawParametersFeatures| f);
    assert!(!features.is_on("shaderDrawParameters"));
    features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.shader_draw_parameters(true));
    assert!(features.is_on("shaderDrawParameters"));
    assert!(!features.is_on("multiview"));
}

#[test]
fn nothing_but_a_features_exact_name_is_on() {
    let features = everything();
    assert!(features.is_on("rayQuery"));
    for name in [
        "RayQuery",
        "rayquery",
        "ray_query",
        "rayQuery ",
        "",
        "VkPhysicalDeviceRayQueryFeaturesKHR",
        "VK_KHR_ray_query",
        "presentModeFifoLatestReady",
    ] {
        assert!(!features.is_on(name), "{name:?}");
    }
}

#[test]
fn every_feature_is_on_when_everything_is() {
    let features = everything();
    for member in listed() {
        assert!(features.is_on(member), "{member}");
    }
}
