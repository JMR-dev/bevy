//! Finds the declarations that a WESL shader uses.
//!
//! wesl 0.6 does the same, but it checks whether an import was found before by
//! the name it is given with `as`. If something else has that name where the
//! import comes from, wesl takes it for the import, and leaves the import out.

use bevy_platform::collections::HashMap;
use wesl::error::UsageError;
use wesl::pass::{Module, UsedItems, Visit};
use wesl::syntax::{GlobalDeclaration, Ident, ModulePath, TypeExpression, Visibility};

use crate::wesl_imports::ImportsByName;
use crate::wesl_validate::declared_name;

/// Where the declarations of each module are, for modules seen before.
#[derive(Default)]
pub(crate) struct Declarations(HashMap<ModulePath, Indices>);

/// Where in a module each declaration is, and what its imports are.
#[derive(Default)]
struct Indices {
    by_name: HashMap<String, usize>,
    /// Identifiers compare by address, so local ones aren't found here.
    by_ident: HashMap<Ident, usize>,
    imports: ImportsByName,
}

impl Indices {
    fn of(module: &Module) -> Self {
        let mut indices = Self {
            imports: ImportsByName::new(&module.imports),
            ..Self::default()
        };
        for (index, declaration) in module.syntax.global_declarations.iter().enumerate() {
            if let Some(name) = declared_name(declaration) {
                indices.by_name.insert(name.to_string(), index);
                indices.by_ident.insert(name.clone(), index);
            }
        }
        indices
    }
}

impl Declarations {
    /// Adds what the declaration `name` of `module` uses to `used`, itself
    /// included, and what that imports to `imported`.
    pub(crate) fn find_used_by_name(
        &mut self,
        module: &Module,
        name: &str,
        used: &mut UsedItems,
        imported: &mut UsedItems,
    ) -> Result<(), UsageError> {
        let indices = self.indices(module);
        if let Some(&index) = indices.by_name.get(name) {
            indices.find_used(module, vec![index], used, imported);
            return Ok(());
        }
        let Some(item) = indices.imports.get(name) else {
            return Err(UsageError::NotFound(module.path.clone(), name.to_string()));
        };
        imported.insert_ident(item.path.clone(), item.ident.clone(), Visibility::Public);
        Ok(())
    }

    /// As [`Self::find_used_by_name`], for all assertions of `module`, which are
    /// a part of every shader that uses the module.
    pub(crate) fn find_used_by_assertions(
        &mut self,
        module: &Module,
        used: &mut UsedItems,
        imported: &mut UsedItems,
    ) {
        let declarations = module.syntax.global_declarations.iter().enumerate();
        let assertions = declarations
            .filter(|(_, declaration)| declaration.is_const_assert())
            .map(|(index, _)| index)
            .collect();
        self.indices(module)
            .find_used(module, assertions, used, imported);
    }

    fn indices(&mut self, module: &Module) -> &Indices {
        self.0
            .entry(module.path.clone())
            .or_insert_with(|| Indices::of(module))
    }
}

impl Indices {
    /// Adds the declarations at `indices` and all they use in `module` to
    /// `used`. Chains of them can be long, so this doesn't recurse.
    fn find_used(
        &self,
        module: &Module,
        mut indices: Vec<usize>,
        used: &mut UsedItems,
        imported: &mut UsedItems,
    ) {
        while let Some(index) = indices.pop() {
            let declaration: &GlobalDeclaration = &module.syntax.global_declarations[index];
            let is_new = declared_name(declaration).is_none_or(|name| {
                used.insert_ident(module.path.clone(), name.clone(), Visibility::Public)
            });
            if !is_new {
                continue;
            }
            Visit::<TypeExpression>::visit_rec(declaration, &mut |usage| match self
                .imports
                .imported(usage, &module.path)
            {
                Some((path, name)) => {
                    imported.insert_ident(path, name, Visibility::Public);
                }
                None => indices.extend(self.by_ident.get(&usage.ident)),
            });
        }
    }
}
