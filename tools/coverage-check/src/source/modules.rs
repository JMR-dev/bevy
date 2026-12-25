//! Finds the files of the modules that a file declares.

use super::{arms, attributes};
use syn::{
    visit::{self, Visit},
    Expr, File, Item, ItemMacro, ItemMod, Lit, Meta,
};

/// A module in a file of its own.
#[derive(Debug)]
pub struct Module {
    /// Where the file can be, as paths in the repository.
    pub files: Vec<String>,
    /// Whether it is declared for tests only.
    pub is_test: bool,
}

/// The modules that the file at `path` declares.
pub(super) fn declared(file: &File, path: &str) -> Vec<Module> {
    let (own_folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let folder = match name {
        "lib.rs" | "main.rs" | "mod.rs" => own_folder,
        _ => path.trim_end_matches(".rs"),
    };
    let mut declarations = Declarations {
        path_folder: own_folder.to_owned(),
        folder: folder.to_owned(),
        in_test: false,
        found: Vec::new(),
    };
    declarations.visit_file(file);
    declarations.found
}

struct Declarations {
    /// What `#[path]` is relative to.
    path_folder: String,
    /// Where other modules are.
    folder: String,
    in_test: bool,
    found: Vec<Module>,
}

impl<'ast> Visit<'ast> for Declarations {
    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        let is_test = self.in_test || attributes::is_test_only(&item.attrs);
        let given = path_attribute(item).map(|path| join(&self.path_folder, &path));
        let usual = format!("{}/{}", self.folder, item.ident);
        if item.content.is_none() {
            let files = match given {
                Some(path) => vec![path],
                None => vec![format!("{usual}.rs"), format!("{usual}/mod.rs")],
            };
            self.found.push(Module { files, is_test });
            return;
        }
        let folder = given.unwrap_or(usual);
        let mut inner = Self {
            path_folder: folder.clone(),
            folder,
            in_test: is_test,
            found: Vec::new(),
        };
        visit::visit_item_mod(&mut inner, item);
        self.found.append(&mut inner.found);
    }

    fn visit_item_macro(&mut self, item: &'ast ItemMacro) {
        if !arms::is_conditional(&item.mac.path) {
            return;
        }
        for arm in arms::arms(&item.mac) {
            // Walking the file reports an arm that can't be read.
            let items: Vec<Item> = arm.items().unwrap_or_default();
            items.iter().for_each(|item| Visit::visit_item(self, item));
        }
    }
}

/// The value of `#[path = "..."]`.
fn path_attribute(item: &ItemMod) -> Option<String> {
    item.attrs.iter().find_map(|attribute| {
        let Meta::NameValue(pair) = &attribute.meta else {
            return None;
        };
        match &pair.value {
            Expr::Lit(value) if pair.path.is_ident("path") => match &value.lit {
                Lit::Str(path) => Some(path.value()),
                _ => None,
            },
            _ => None,
        }
    })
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
