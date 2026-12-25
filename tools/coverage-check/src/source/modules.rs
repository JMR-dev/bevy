//! Finds the files of the modules that a file declares.

use crate::condition::Condition;
use syn::{Expr, ExprLit, ItemMod, Lit};

/// A module in a file of its own.
#[derive(Debug)]
pub struct Module {
    /// Where the file can be, as paths in the repository.
    pub files: Vec<String>,
    /// What has to hold for it to be compiled, apart from what the file around
    /// needs.
    pub condition: Condition,
}

/// Where the modules declared at some place are.
#[derive(Clone)]
pub(super) struct Folders {
    /// What `#[path]` is relative to.
    of_paths: String,
    /// Where other modules are.
    of_modules: String,
}

impl Folders {
    /// Those for the top of the file at `path`.
    pub(super) fn of_file(path: &str) -> Self {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let of_modules = match name {
            "lib.rs" | "main.rs" | "mod.rs" => folder,
            _ => path.trim_end_matches(".rs"),
        };
        Self {
            of_paths: folder.to_owned(),
            of_modules: of_modules.to_owned(),
        }
    }

    /// Those inside a module with its content in place.
    pub(super) fn inside(&self, module: &ItemMod) -> Self {
        let folder = self.given(module).unwrap_or_else(|| self.usual(module));
        Self {
            of_paths: folder.clone(),
            of_modules: folder,
        }
    }

    /// Where the file of a module can be.
    pub(super) fn files(&self, module: &ItemMod) -> Vec<String> {
        let usual = self.usual(module);
        match self.given(module) {
            Some(path) => vec![path],
            None => vec![format!("{usual}.rs"), format!("{usual}/mod.rs")],
        }
    }

    fn usual(&self, module: &ItemMod) -> String {
        format!("{}/{}", self.of_modules, module.ident)
    }

    /// The path in `#[path = "..."]`.
    fn given(&self, module: &ItemMod) -> Option<String> {
        let mut attributes = module.attrs.iter();
        let path = attributes.find(|attribute| attribute.path().is_ident("path"))?;
        match &path.meta.require_name_value().ok()?.value {
            Expr::Lit(ExprLit {
                lit: Lit::Str(path),
                ..
            }) => Some(join(&self.of_paths, &path.value())),
            _ => None,
        }
    }
}

/// Appends a relative path, following `.` and `..`.
fn join(folder: &str, path: &str) -> String {
    let mut parts: Vec<_> = folder.split('/').collect();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}
