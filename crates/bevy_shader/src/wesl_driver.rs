//! Runs the passes of the WESL compiler.
//!
//! `wesl::compile` does the same, but wesl 0.6 never returns when modules
//! import a name from each other in a circle. The same happens to some imports
//! that are renamed and don't form a circle. So this looks up imported names
//! itself. It also finds what names stand for in [`crate::wesl_names`], what a
//! shader uses in [`crate::wesl_usage`], and mistakes in
//! [`crate::wesl_validate`].

use core::cell::RefCell;

use bevy_platform::collections::{HashMap, HashSet};
use wesl::error::{Detail, Diagnostic, Error, UsageError};
use wesl::mangler::EscapeMangler;
use wesl::pass::{self, CompileResult, CompilerDriver, Module, UsedItems, Visit};
use wesl::sourcemap::SourceMapper;
use wesl::syntax::{
    GlobalDeclaration, Ident, ModulePath, TranslationUnit, TypeExpression, Visibility,
};
use wesl::{Features, Resolver};

use crate::wesl_imports::ImportsByName;
use crate::wesl_names::refer_to_declarations;
use crate::wesl_usage::Declarations;
use crate::wesl_validate::{declared_name, validate_module, validate_shader};

/// A module and a name in it.
type Name = (ModulePath, String);

/// Compiles the module at `path` and what it imports.
pub(crate) fn compile(
    path: &ModulePath,
    features: &Features,
    resolver: &impl Resolver,
) -> Result<CompileResult, Error> {
    let source_mapper = SourceMapper::new(path.clone(), resolver, &EscapeMangler);
    let result = Driver {
        main_path: path,
        features,
        source_mapper: &source_mapper,
        analyzed: RefCell::default(),
        declarations: RefCell::default(),
    }
    .compile();
    let source_map = source_mapper.finish();
    result.map_err(|error| {
        let mut diagnostic = Diagnostic::from(error).with_sourcemap(&source_map);
        mark_whole_characters(&mut diagnostic.detail);
        diagnostic.into()
    })
}

/// Extends what an error marks in the source to whole characters. Printing the
/// error would panic otherwise.
fn mark_whole_characters(detail: &mut Detail) {
    let (Some(source), Some(span)) = (&detail.source, &mut detail.span) else {
        return;
    };
    span.start = source.floor_char_boundary(span.start);
    span.end = if span.end > source.len() {
        // Errors at the end of the source mark one byte more than there is.
        source.len() + 1
    } else {
        source.ceil_char_boundary(span.end)
    };
}

struct Driver<'a> {
    main_path: &'a ModulePath,
    features: &'a Features,
    source_mapper: &'a SourceMapper<'a>,
    analyzed: RefCell<HashSet<Name>>,
    declarations: RefCell<Declarations>,
}

impl Driver<'_> {
    /// Says which module an error is in. Otherwise it would be shown in the main
    /// module, where its position means nothing.
    fn in_module(&self, path: &ModulePath, error: impl Into<Diagnostic<Error>>) -> Error {
        error
            .into()
            .with_module_path(path.clone(), self.source_mapper.display_name(path))
            .into()
    }
}

impl CompilerDriver for Driver<'_> {
    fn main_path(&self) -> &ModulePath {
        self.main_path
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        self.source_mapper.canonical_path(path)
    }

    fn module_usage_analysis(
        &self,
        module: &Module,
        already_used: &mut UsedItems,
        to_analyze: &mut UsedItems,
    ) -> Result<(), Error> {
        let is_new = already_used.insert_module(module.path.clone(), Default::default());
        if is_new {
            let mut declarations = self.declarations.borrow_mut();
            declarations.find_used_by_assertions(module, already_used, to_analyze);
        }
        Ok(())
    }

    /// Analyzes each name once. The compiler goes on until there is no name
    /// left, and names imported in a circle would keep adding each other.
    fn usage_analysis(
        &self,
        module: &Module,
        name: &str,
        _min_visibility: Visibility,
        already_used: &mut UsedItems,
        to_analyze: &mut UsedItems,
    ) -> Result<(), Error> {
        let is_new = self
            .analyzed
            .borrow_mut()
            .insert((module.path.clone(), name.to_string()));
        if is_new {
            let mut declarations = self.declarations.borrow_mut();
            declarations.find_used_by_name(module, name, already_used, to_analyze)?;
        }
        Ok(())
    }

    fn load_module(&mut self, path: &ModulePath) -> Result<TranslationUnit, Error> {
        let mut module = pass::load_module(path, self.source_mapper)?;
        pass::condcomp(&mut module, self.features).map_err(|error| self.in_module(path, error))?;
        refer_to_declarations(&mut module);
        validate_module(&mut module).map_err(|error| self.in_module(path, error))?;
        Ok(module)
    }

    fn link(
        &self,
        modules: &mut Vec<Module>,
        used_items: &UsedItems,
    ) -> Result<TranslationUnit, Error> {
        link_imported_names(modules, used_items, self.source_mapper)?;
        for module in modules.iter_mut() {
            if module.path != *self.main_path {
                pass::mangle(&mut module.syntax, &module.path, self.source_mapper);
            }
        }
        let mut shader = pass::link(modules, Some(used_items));
        validate_shader(&mut shader)?;
        Ok(shader)
    }
}

/// Makes the used declarations refer to what they import by its declaration.
fn link_imported_names(
    modules: &mut [Module],
    used_items: &UsedItems,
    resolver: &impl Resolver,
) -> Result<(), Error> {
    let mut names = Names::new(modules, resolver);
    for module in modules {
        let Module {
            syntax,
            path,
            imports,
        } = module;
        // The others aren't linked, and what they import may not be loaded.
        let is_used = |declaration: &GlobalDeclaration| match declared_name(declaration) {
            Some(name) => used_items.get_ident(path, name).is_some(),
            None => matches!(declaration, GlobalDeclaration::ConstAssert(_)),
        };
        let imports_by_name = ImportsByName::new(imports.iter());
        let mut result = Ok(());
        for declaration in &mut syntax.global_declarations {
            if !is_used(declaration) {
                continue;
            }
            let declaration: &mut GlobalDeclaration = declaration;
            Visit::<TypeExpression>::visit_rec_mut(declaration, &mut |usage| {
                let Some((from, name)) = imports_by_name.imported(usage, path) else {
                    return;
                };
                match names.declaration((resolver.canonical_path(&from), name.to_string())) {
                    Ok(ident) => {
                        usage.path = None;
                        usage.ident = ident;
                    }
                    Err(error) => result = Err(error),
                }
            });
        }
        result?;
    }
    Ok(())
}

/// What each name in the modules of a shader stands for.
struct Names {
    declarations: HashMap<Name, Ident>,
    imports: HashMap<Name, Name>,
}

impl Names {
    fn new(modules: &[Module], resolver: &impl Resolver) -> Self {
        let mut names = Self {
            declarations: HashMap::default(),
            imports: HashMap::default(),
        };
        for module in modules {
            let in_module = |name: &Ident| (module.path.clone(), name.to_string());
            for declaration in &module.syntax.global_declarations {
                if let Some(name) = declared_name(declaration) {
                    names.declarations.insert(in_module(name), name.clone());
                }
            }
            for (name, item) in &module.imports {
                let from = resolver.canonical_path(&item.path);
                names
                    .imports
                    .insert(in_module(name), (from, item.ident.to_string()));
            }
        }
        names
    }

    /// Follows `name` through the modules that import it, to its declaration.
    fn declaration(&mut self, mut name: Name) -> Result<Ident, Error> {
        let mut passed = HashSet::new();
        let ident = loop {
            if let Some(ident) = self.declarations.get(&name) {
                break ident.clone();
            }
            let Some(next) = self.imports.get(&name) else {
                return Err(UsageError::NotFound(name.0, name.1).into());
            };
            if !passed.insert(name) {
                let (path, name) = next;
                return Err(Error::Custom(format!(
                    "`{path}::{name}` is imported in a circle, and declared nowhere"
                )));
            }
            name = next.clone();
        };
        // Remember them, so that long chains are followed only once.
        for name in passed {
            self.declarations.insert(name, ident.clone());
        }
        Ok(ident)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_can_be_printed_wherever_they_are() {
        let source = "é+\u{2028}x—";
        for start in 0..source.len() + 4 {
            for end in start..source.len() + 4 {
                let mut diagnostic = Diagnostic::from(Error::Custom("a mistake".to_string()))
                    .with_source(source.to_string())
                    .with_span(wesl::syntax::Span::new(start..end));
                mark_whole_characters(&mut diagnostic.detail);
                let message = diagnostic.render_plain().to_string();
                assert!(message.contains("a mistake"), "{start}..{end}: {message}");
            }
        }
    }
}
