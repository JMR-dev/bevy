//! Finds what imported names stand for.
//!
//! wesl 0.6 does the same, but a path can start with the name of an imported
//! module, and it goes through all imports to tell if one does.

use bevy_platform::collections::HashMap;
use wesl::pass::ImportedItem;
use wesl::syntax::{Ident, ModulePath, PathOrigin, TypeExpression};

/// The imports of a module by the names they have in it.
#[derive(Default)]
pub(crate) struct ImportsByName(HashMap<String, (Ident, ImportedItem)>);

impl ImportsByName {
    pub(crate) fn new<'a>(
        imports: impl IntoIterator<Item = (&'a Ident, &'a ImportedItem)>,
    ) -> Self {
        let by_name = |(name, item): (&Ident, &ImportedItem)| {
            (name.to_string(), (name.clone(), item.clone()))
        };
        Self(imports.into_iter().map(by_name).collect())
    }

    /// What is imported as `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&ImportedItem> {
        self.0.get(name).map(|(_, item)| item)
    }

    /// The module that `usage` refers to, and the name there. `None` if it is
    /// neither imported nor has a path. `path` is that of the module it is in.
    pub(crate) fn imported(
        &self,
        usage: &TypeExpression,
        path: &ModulePath,
    ) -> Option<(ModulePath, Ident)> {
        let Some(inline) = &usage.path else {
            let (name, item) = self.0.get(usage.ident.name().as_str())?;
            // Identifiers compare by address, and a local name has its own.
            return (*name == usage.ident).then(|| (item.path.clone(), item.ident.clone()));
        };
        let module = match &inline.origin {
            PathOrigin::Package(first) => self.get(first),
            _ => None,
        };
        let from = match module {
            Some(module) => {
                let mut start = module.path.clone();
                start.push(&module.ident.name());
                start.join(inline.components.iter().cloned())
            }
            None => path.join_path(inline),
        };
        Some((from, usage.ident.clone()))
    }
}
