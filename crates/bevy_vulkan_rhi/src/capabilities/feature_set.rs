//! A set of device features: what is requested, or what a device supports.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use ash::vk;

use crate::capabilities::capability::Feature;
use crate::capabilities::feature_info::{FeatureStructInfo, Provider};
use crate::capabilities::generated::CORE_FEATURE_MEMBERS;
use crate::capabilities::raw_features::{
    core_from_bools, core_to_bools, struct_from_bools, struct_to_bools, FeatureStruct,
};
use crate::capabilities::registry::feature_struct;

/// The structs that gather a core version's features, and that version.
/// Each conflicts with the separate structs its version absorbed.
const VERSION_STRUCTS: [(vk::StructureType, u32); 3] = [
    (
        vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_1_FEATURES,
        vk::API_VERSION_1_1,
    ),
    (
        vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES,
        vk::API_VERSION_1_2,
    ),
    (
        vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_3_FEATURES,
        vk::API_VERSION_1_3,
    ),
];

/// Device features: the core `VkPhysicalDeviceFeatures` and any number of
/// structs that extend `VkPhysicalDeviceFeatures2`, each kept as its
/// `VkBool32` members so the set is plain data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureSet {
    core: Vec<vk::Bool32>,
    /// Keyed by raw `sType`, so the chain order is stable.
    structs: BTreeMap<i32, Vec<vk::Bool32>>,
}

/// A requested feature the device doesn't support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingFeature {
    /// The C struct name, such as `VkPhysicalDeviceVulkan12Features`.
    pub structure: &'static str,
    /// The member name, such as `timelineSemaphore`.
    pub member: &'static str,
}

/// A core-version struct chained together with a struct that version absorbed,
/// which `vkCreateDevice` forbids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureConflict {
    /// The version struct, such as `VkPhysicalDeviceVulkan11Features`.
    pub version_struct: &'static str,
    /// The absorbed struct, such as `VkPhysicalDevice16BitStorageFeatures`.
    pub other: &'static str,
}

impl Default for FeatureSet {
    fn default() -> Self {
        Self {
            core: alloc::vec![vk::FALSE; CORE_FEATURE_MEMBERS.len()],
            structs: BTreeMap::new(),
        }
    }
}

impl FeatureSet {
    /// Turns on the core features `set` enables.
    pub fn enable_core(
        &mut self,
        set: impl FnOnce(vk::PhysicalDeviceFeatures) -> vk::PhysicalDeviceFeatures,
    ) {
        let enabled = core_to_bools(&set(vk::PhysicalDeviceFeatures::default()));
        merge(&mut self.core, &enabled);
    }

    /// Turns on the members of `T` that `set` enables, adding `T` if needed.
    pub fn enable<T: FeatureStruct>(&mut self, set: impl FnOnce(T) -> T) {
        let enabled = struct_to_bools(&set(T::default()));
        self.merge_struct(T::STRUCTURE_TYPE, &enabled);
    }

    /// Turns on the member `needed` of each held struct whose member
    /// `feature` is on.
    pub(crate) fn enable_beside(&mut self, feature: Feature, needed: Feature) {
        for (s_type, bools) in &mut self.structs {
            let members = info_for(*s_type).members;
            let place =
                |feature: Feature| members.iter().position(|member| *member == feature.name());
            if let (Some(feature), Some(needed)) = (place(feature), place(needed))
                && bools[feature] == vk::TRUE
            {
                bools[needed] = vk::TRUE;
            }
        }
    }

    /// Turns on everything `other` enables.
    pub fn union_with(&mut self, other: &FeatureSet) {
        merge(&mut self.core, &other.core);
        for (s_type, bools) in other.structs() {
            self.merge_struct(s_type, bools);
        }
    }

    /// The core features.
    pub fn core(&self) -> vk::PhysicalDeviceFeatures {
        core_from_bools(&self.core)
    }

    /// `T`'s members, or `None` when the set doesn't hold `T`.
    pub fn get<T: FeatureStruct>(&self) -> Option<T> {
        let bools = self.structs.get(&T::STRUCTURE_TYPE.as_raw())?;
        Some(struct_from_bools(bools))
    }

    /// Whether the feature named `member`, such as `wideLines`, is on in
    /// the core features or any held struct.
    pub fn is_on(&self, member: &str) -> bool {
        self.holds_on(member)
    }

    /// Whether `feature` is on in the core features or any held struct.
    pub(crate) fn has(&self, feature: Feature) -> bool {
        self.holds_on(feature.name())
    }

    fn holds_on(&self, member: &str) -> bool {
        let on_in = |names: &[&str], bools: &[vk::Bool32]| {
            names
                .iter()
                .zip(bools)
                .any(|(name, bool)| *name == member && *bool == vk::TRUE)
        };
        on_in(CORE_FEATURE_MEMBERS, &self.core)
            || self
                .structs
                .iter()
                .any(|(s_type, bools)| on_in(info_for(*s_type).members, bools))
    }

    /// The name of each feature that is on, in the core features and in
    /// every held struct. A name several held structs have on comes once
    /// for each.
    pub(crate) fn names_on(&self) -> impl Iterator<Item = &'static str> + '_ {
        let core = CORE_FEATURE_MEMBERS.iter().zip(&self.core);
        let held = self
            .structs
            .iter()
            .flat_map(|(s_type, bools)| info_for(*s_type).members.iter().zip(bools));
        core.chain(held)
            .filter(|(_, on)| **on == vk::TRUE)
            .map(|(name, _)| *name)
    }

    /// The features enabled here that `supported` lacks, in a stable order.
    pub fn missing_from(&self, supported: &FeatureSet) -> Vec<MissingFeature> {
        let mut missing = missing_members(
            "VkPhysicalDeviceFeatures",
            CORE_FEATURE_MEMBERS,
            &self.core,
            &supported.core,
        );
        for (s_type, bools) in &self.structs {
            let info = info_for(*s_type);
            let empty = Vec::new();
            let offered = supported.structs.get(s_type).unwrap_or(&empty);
            missing.extend(missing_members(info.name, info.members, bools, offered));
        }
        missing
    }

    /// Version structs held together with structs their version absorbed.
    pub fn conflicts(&self) -> Vec<FeatureConflict> {
        let mut conflicts = Vec::new();
        for (version_type, version) in VERSION_STRUCTS {
            if !self.structs.contains_key(&version_type.as_raw()) {
                continue;
            }
            for s_type in self.structs.keys() {
                let info = info_for(*s_type);
                let is_version_struct = VERSION_STRUCTS
                    .iter()
                    .any(|(other, _)| other.as_raw() == *s_type);
                if !is_version_struct && info.providers.contains(&Provider::Core(version)) {
                    conflicts.push(FeatureConflict {
                        version_struct: info_for(version_type.as_raw()).name,
                        other: info.name,
                    });
                }
            }
        }
        conflicts
    }

    /// Each held struct's `sType` and members, in chain order.
    pub(crate) fn structs(&self) -> impl Iterator<Item = (vk::StructureType, &[vk::Bool32])> {
        self.structs
            .iter()
            .map(|(s_type, bools)| (vk::StructureType::from_raw(*s_type), bools.as_slice()))
    }

    /// Builds a set from raw members, as read back from the driver.
    pub(crate) fn from_raw(
        core: vk::PhysicalDeviceFeatures,
        structs: impl Iterator<Item = (vk::StructureType, Vec<vk::Bool32>)>,
    ) -> Self {
        Self {
            core: core_to_bools(&core),
            structs: structs
                .map(|(s_type, bools)| (s_type.as_raw(), bools))
                .collect(),
        }
    }

    fn merge_struct(&mut self, s_type: vk::StructureType, enabled: &[vk::Bool32]) {
        let held = self
            .structs
            .entry(s_type.as_raw())
            .or_insert_with(|| alloc::vec![vk::FALSE; enabled.len()]);
        merge(held, enabled);
    }
}

fn merge(held: &mut [vk::Bool32], enabled: &[vk::Bool32]) {
    for (held, enabled) in held.iter_mut().zip(enabled) {
        if *enabled != vk::FALSE {
            *held = vk::TRUE;
        }
    }
}

fn info_for(s_type: i32) -> &'static FeatureStructInfo {
    feature_struct(vk::StructureType::from_raw(s_type))
        .expect("a FeatureSet only holds structs from the generated table")
}

fn missing_members(
    structure: &'static str,
    members: &'static [&'static str],
    requested: &[vk::Bool32],
    offered: &[vk::Bool32],
) -> Vec<MissingFeature> {
    members
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            requested[*index] != vk::FALSE
                && offered.get(*index).is_none_or(|&bit| bit == vk::FALSE)
        })
        .map(|(_, &member)| MissingFeature { structure, member })
        .collect()
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use ash::vk;

    use super::*;

    fn missing_names(missing: &[MissingFeature]) -> Vec<(&str, &str)> {
        missing
            .iter()
            .map(|feature| (feature.structure, feature.member))
            .collect()
    }

    #[test]
    fn reads_back_what_was_enabled() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
        let vulkan12 = features
            .get::<vk::PhysicalDeviceVulkan12Features>()
            .unwrap();
        assert_eq!(vulkan12.timeline_semaphore, vk::TRUE);
        assert_eq!(vulkan12.buffer_device_address, vk::FALSE);
        assert!(features
            .get::<vk::PhysicalDeviceVulkan13Features>()
            .is_none());
    }

    #[test]
    fn enabling_again_adds_to_what_was_enabled() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan13Features| f.dynamic_rendering(true));
        features.enable(|f: vk::PhysicalDeviceVulkan13Features| f.synchronization2(true));
        let vulkan13 = features
            .get::<vk::PhysicalDeviceVulkan13Features>()
            .unwrap();
        assert_eq!(vulkan13.dynamic_rendering, vk::TRUE);
        assert_eq!(vulkan13.synchronization2, vk::TRUE);
    }

    #[test]
    fn union_holds_what_either_set_enables() {
        let mut first = FeatureSet::default();
        first.enable_core(|f| f.sampler_anisotropy(true));
        first.enable(|f: vk::PhysicalDeviceVulkan13Features| f.dynamic_rendering(true));
        let mut second = FeatureSet::default();
        second.enable(|f: vk::PhysicalDeviceVulkan13Features| f.synchronization2(true));
        second.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.mesh_shader(true));
        first.union_with(&second);
        assert_eq!(first.core().sampler_anisotropy, vk::TRUE);
        let vulkan13 = first.get::<vk::PhysicalDeviceVulkan13Features>().unwrap();
        assert_eq!(vulkan13.dynamic_rendering, vk::TRUE);
        assert_eq!(vulkan13.synchronization2, vk::TRUE);
        assert!(first
            .get::<vk::PhysicalDeviceMeshShaderFeaturesEXT>()
            .is_some());
    }

    #[test]
    fn reads_back_core_features() {
        let mut features = FeatureSet::default();
        features.enable_core(|f| f.sampler_anisotropy(true));
        assert_eq!(features.core().sampler_anisotropy, vk::TRUE);
        assert_eq!(features.core().geometry_shader, vk::FALSE);
    }

    #[test]
    fn names_requested_features_that_are_unsupported() {
        let mut requested = FeatureSet::default();
        requested.enable_core(|f| f.sampler_anisotropy(true).geometry_shader(true));
        requested.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
        requested.enable(|f: vk::PhysicalDeviceVulkan13Features| f.dynamic_rendering(true));
        let mut supported = FeatureSet::default();
        supported.enable_core(|f| f.sampler_anisotropy(true));
        supported.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
        assert_eq!(
            missing_names(&requested.missing_from(&supported)),
            vec![
                ("VkPhysicalDeviceFeatures", "geometryShader"),
                ("VkPhysicalDeviceVulkan13Features", "dynamicRendering"),
            ]
        );
        assert!(supported.missing_from(&requested).is_empty());
    }

    #[test]
    fn flags_a_version_struct_chained_with_a_struct_it_absorbed() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
        features.enable(|f: vk::PhysicalDevice16BitStorageFeatures| {
            f.storage_buffer16_bit_access(true)
        });
        let conflicts = features.conflicts();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(
            conflicts[0].version_struct,
            "VkPhysicalDeviceVulkan11Features"
        );
        assert_eq!(conflicts[0].other, "VkPhysicalDevice16BitStorageFeatures");
    }

    #[test]
    fn version_structs_chain_together_without_conflict() {
        let mut features = FeatureSet::default();
        features.enable(|f: vk::PhysicalDeviceVulkan11Features| f.multiview(true));
        features.enable(|f: vk::PhysicalDeviceVulkan12Features| f.timeline_semaphore(true));
        features.enable(|f: vk::PhysicalDeviceVulkan13Features| f.dynamic_rendering(true));
        features.enable(|f: vk::PhysicalDeviceMeshShaderFeaturesEXT| f.mesh_shader(true));
        assert!(features.conflicts().is_empty());
    }

    #[test]
    fn names_each_enabled_feature() {
        let mut features = FeatureSet::default();
        features.enable_core(|f| f.wide_lines(true));
        features.enable(|f: vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT| {
            f.extended_dynamic_state3_polygon_mode(true)
        });
        assert!(features.is_on("wideLines"));
        assert!(features.is_on("extendedDynamicState3PolygonMode"));
        assert!(!features.is_on("extendedDynamicState3DepthClampEnable"));
        assert!(!features.is_on("largePoints"));
        assert!(!features.is_on("notAFeature"));
    }
}
