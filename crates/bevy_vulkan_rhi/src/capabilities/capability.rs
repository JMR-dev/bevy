//! Features and extensions as values, so that a device is only asked for
//! names the generated tables have.

use core::ffi::CStr;

use crate::capabilities::generated::{CORE_FEATURE_MEMBERS, FEATURE_STRUCT_TABLES};

/// A device feature, by the name of its `VkBool32` member. A core
/// version's struct and the struct it absorbed have members of one name,
/// which are one feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Feature {
    name: &'static str,
}

impl Feature {
    /// The feature whose member is called `name`, as in `rayQuery`. A name
    /// the generated tables lack fails to compile where a constant is made
    /// of it, as in [`super::feature_names`], and panics anywhere else.
    pub(crate) const fn new(name: &'static str) -> Self {
        assert!(
            is_listed(name),
            "no generated feature struct has a member of this name"
        );
        Self { name }
    }

    /// A feature of an extension newer than the generated tables, which no
    /// device here has on. A rule may name one to refuse what needs it.
    /// Fails like [`Self::new`] once the tables list `name`.
    pub(crate) const fn newer_than_tables(name: &'static str) -> Self {
        assert!(
            !is_listed(name),
            "the generated tables list this feature now"
        );
        Self { name }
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

/// Whether the core features or a generated struct have a member called
/// `name`. The loops count by hand because iterators don't run in
/// constants.
const fn is_listed(name: &str) -> bool {
    if has_member(CORE_FEATURE_MEMBERS, name) {
        return true;
    }
    let mut table = 0;
    while table < FEATURE_STRUCT_TABLES.len() {
        let structs = FEATURE_STRUCT_TABLES[table];
        let mut index = 0;
        while index < structs.len() {
            if has_member(structs[index].members, name) {
                return true;
            }
            index += 1;
        }
        table += 1;
    }
    false
}

const fn has_member(members: &[&str], name: &str) -> bool {
    let mut index = 0;
    while index < members.len() {
        if is_same(members[index], name) {
            return true;
        }
        index += 1;
    }
    false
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
