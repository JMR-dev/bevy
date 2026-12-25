//! Walks through a parsed file and notes its functions, items and tests.

use super::{
    arms::{self, is_conditional},
    attributes, lines,
    modules::Folders,
    names, tokens, Module, Piece, Source, Span,
};
use crate::condition::Condition;
use quote::ToTokens;
use syn::{
    parse::Parse,
    visit::{self, Visit},
    Attribute, Block, Expr, ExprArray, ExprCall, ExprClosure, ExprMethodCall, ExprTuple,
    FieldValue, File, ImplItem, ImplItemConst, ImplItemFn, ImplItemMacro, Item, ItemFn, ItemMacro,
    ItemMod, Macro, Signature, Stmt, TraitItem, TraitItemConst, TraitItemFn, TraitItemMacro,
    TypeMacro,
};

/// Everything about the file at `path` but its lines, or the line of an error
/// with what is wrong there.
pub(super) fn walk(file: &File, path: &str) -> Result<Source, (usize, String)> {
    let mut walk = Walk {
        names: Vec::new(),
        conditions: Vec::new(),
        folders: Folders::of_file(path),
        in_function: false,
        is_nested: false,
        source: Source::default(),
        error: None,
    };
    let condition = attributes::condition_of_file(&file.attrs);
    if condition.needs_test() {
        walk.source.tests.push(Span::new(1, usize::MAX));
    }
    walk.under(condition, |walk| walk.visit_file(file));
    walk.source.pieces.sort_by_key(|piece| piece.span.first);
    match walk.error {
        Some(error) => Err(error),
        None => Ok(walk.source),
    }
}

struct Walk {
    /// The names of the items around the current one.
    names: Vec<String>,
    /// What has to hold for the current code to be compiled.
    conditions: Vec<Condition>,
    /// Where modules declared here are.
    folders: Folders,
    /// Whether the code around is in a function or closure. Otherwise only
    /// the compiler runs it, and reports leave it out.
    in_function: bool,
    /// Whether there is a function or closure further out too, such as around
    /// the module that the code is in.
    is_nested: bool,
    source: Source,
    /// The first error. Visiting goes on, but its results are of no use then.
    error: Option<(usize, String)>,
}

impl Walk {
    /// Notes an item, and visits what is inside it.
    fn item(
        &mut self,
        attrs: &[Attribute],
        item: &impl ToTokens,
        name: String,
        inside: impl FnOnce(&mut Self),
    ) {
        let was_in_function = core::mem::replace(&mut self.in_function, false);
        self.names.push(name);
        let place = (lines(item), self.names.join("::"));
        self.source.places.push(place);
        self.attributed(attrs, item, inside);
        self.names.pop();
        self.in_function = was_in_function;
    }

    /// Visits code under the conditions of its attributes.
    fn attributed(
        &mut self,
        attrs: &[Attribute],
        code: &impl ToTokens,
        inside: impl FnOnce(&mut Self),
    ) {
        let condition = attributes::condition(attrs.iter().map(|attr| &attr.meta));
        if condition.needs_test() {
            self.source.tests.push(lines(code));
        }
        self.under(condition, inside);
    }

    /// Whether the current code has a condition apart from those around it.
    fn has_own_condition(&self) -> bool {
        self.conditions.last() != Some(&Condition::ALWAYS)
    }

    /// Visits code that is only compiled under a condition.
    fn under(&mut self, condition: Condition, inside: impl FnOnce(&mut Self)) {
        self.conditions.push(condition);
        inside(self);
        self.conditions.pop();
    }

    /// Visits the code of a function or closure.
    fn body(&mut self, inside: impl FnOnce(&mut Self)) {
        let outside = (self.in_function, self.is_nested);
        (self.in_function, self.is_nested) = (true, true);
        inside(self);
        (self.in_function, self.is_nested) = outside;
    }

    /// Notes code that the check has to account for.
    fn piece(&mut self, span: Span, can_be_wrapped: bool) {
        let condition = Condition::all(self.conditions.clone());
        if !condition.needs_test() {
            self.source.pieces.push(Piece {
                span,
                condition,
                can_be_wrapped,
            });
        }
    }

    /// Notes a function, and visits what is inside it. One inside another
    /// function is only noted if it has a condition of its own.
    fn function(
        &mut self,
        attrs: &[Attribute],
        item: &impl ToTokens,
        signature: &Signature,
        block: &Block,
    ) {
        let is_inner = self.in_function;
        self.item(attrs, item, signature.ident.to_string(), |walk| {
            if !is_inner {
                let span = Span::new(lines(signature).first, lines(block).last);
                walk.piece(span, walk.is_nested);
            } else if walk.has_own_condition() {
                walk.piece(lines(item), true);
            }
            walk.body(|walk| walk.visit_block(block));
        });
    }

    /// Notes a macro outside of functions, whose arms hold items of the kind
    /// `T` if it is conditional.
    fn outer_macro<T: Parse>(
        &mut self,
        attrs: &[Attribute],
        item: &impl ToTokens,
        mac: &Macro,
        visit: impl Fn(&mut Self, &T),
    ) {
        self.item(attrs, item, name_of_macro(mac), |walk| {
            if !is_conditional(&mac.path) {
                walk.macro_functions(mac);
                return;
            }
            for arm in walk.expect(arms::arms(mac), mac) {
                let items = walk.expect(arm.items(), mac);
                walk.under(arm.condition, |walk| {
                    items.iter().for_each(|item| visit(walk, item));
                });
            }
        });
    }

    /// Notes the functions in a macro's definition or arguments.
    fn macro_functions(&mut self, mac: &Macro) {
        let name = mac.path.segments.last();
        if name.is_some_and(|name| tokens::is_quoting(&name.ident)) {
            return;
        }
        for function in tokens::functions(mac.tokens.clone()) {
            if function.condition.needs_test() {
                self.source.tests.push(function.span);
            }
            let name = format!("{}::{}", self.names.join("::"), function.name);
            self.source.places.push((function.span, name));
            // The macro may have conditions of its own.
            let condition = Condition::all(vec![function.condition, Condition::unknown()]);
            self.under(condition, |walk| walk.piece(function.span, false));
        }
    }

    /// The value, or an empty one after noting an error in this code.
    fn expect<T: Default>(&mut self, result: syn::Result<T>, code: &impl ToTokens) -> T {
        result.unwrap_or_else(|error| {
            let line = error.span().start().line;
            let around = lines(code);
            // An error at the end of the code has no place of its own.
            let line = if around.contains(line) {
                line
            } else {
                around.first
            };
            self.error.get_or_insert((line, error.to_string()));
            T::default()
        })
    }

    /// Notes code inside a function if it has a condition, and visits it.
    fn conditional(
        &mut self,
        attrs: &[Attribute],
        code: &impl ToTokens,
        inside: impl FnOnce(&mut Self),
    ) {
        self.attributed(attrs, code, |walk| {
            if walk.in_function && walk.has_own_condition() {
                walk.piece(lines(code), true);
            }
            inside(walk);
        });
    }

    /// Visits the arguments of a call, or the elements of an array or tuple,
    /// any of which can have a condition.
    fn parts<'a>(&mut self, parts: impl IntoIterator<Item = &'a Expr>) {
        for part in parts {
            let attrs = self.expect(attributes::of_expression(part), part);
            self.conditional(&attrs, part, |walk| Visit::visit_expr(walk, part));
        }
    }
}

/// Whether a statement does something. Items are noted by themselves, while
/// `()` and a `let` without a value do nothing.
fn is_executable(statement: &Stmt) -> bool {
    match statement {
        Stmt::Item(_) => false,
        Stmt::Local(local) => local.init.is_some(),
        Stmt::Expr(Expr::Tuple(tuple), _) => !tuple.elems.is_empty(),
        Stmt::Expr(..) | Stmt::Macro(_) => true,
    }
}

fn name_of_macro(mac: &Macro) -> String {
    format!("{}!", names::compact(&mac.path))
}

impl<'ast> Visit<'ast> for Walk {
    fn visit_item(&mut self, item: &'ast Item) {
        let (attrs, name) = match item {
            Item::Const(item) => (&item.attrs, item.ident.to_string()),
            Item::Enum(item) => (&item.attrs, item.ident.to_string()),
            Item::Impl(item) => (&item.attrs, names::of_impl(item)),
            Item::Static(item) => (&item.attrs, item.ident.to_string()),
            Item::Struct(item) => (&item.attrs, item.ident.to_string()),
            Item::Trait(item) => (&item.attrs, item.ident.to_string()),
            Item::Union(item) => (&item.attrs, item.ident.to_string()),
            // Functions, macros and modules have more to note.
            _ => return visit::visit_item(self, item),
        };
        self.item(attrs, item, name, |walk| visit::visit_item(walk, item));
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if item.content.is_some() {
            let inner = self.folders.inside(item);
            let outer = core::mem::replace(&mut self.folders, inner);
            self.item(&item.attrs, item, item.ident.to_string(), |walk| {
                visit::visit_item_mod(walk, item);
            });
            self.folders = outer;
            return;
        }
        self.attributed(&item.attrs, item, |walk| {
            walk.source.modules.push(Module {
                files: walk.folders.files(item),
                condition: Condition::all(walk.conditions.clone()),
            });
        });
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.function(&item.attrs, item, &item.sig, &item.block);
    }

    fn visit_impl_item_const(&mut self, item: &'ast ImplItemConst) {
        self.item(&item.attrs, item, item.ident.to_string(), |walk| {
            visit::visit_impl_item_const(walk, item);
        });
    }

    fn visit_trait_item_const(&mut self, item: &'ast TraitItemConst) {
        self.item(&item.attrs, item, item.ident.to_string(), |walk| {
            visit::visit_trait_item_const(walk, item);
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.function(&item.attrs, item, &item.sig, &item.block);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast TraitItemFn) {
        if let Some(block) = &item.default {
            self.function(&item.attrs, item, &item.sig, block);
        }
    }

    fn visit_item_macro(&mut self, item: &'ast ItemMacro) {
        match &item.ident {
            Some(name) => self.item(&item.attrs, item, format!("{name}!"), |walk| {
                let is_for_tests = Condition::all(walk.conditions.clone()).needs_test();
                if !is_for_tests && tokens::hides_code(item.mac.tokens.clone()) {
                    let line = lines(&item.mac).first;
                    walk.source.hiding_macros.push((line, name.to_string()));
                }
                walk.macro_functions(&item.mac);
            }),
            None => self.outer_macro(&item.attrs, item, &item.mac, |walk, item: &Item| {
                walk.visit_item(item);
            }),
        }
    }

    fn visit_impl_item_macro(&mut self, item: &'ast ImplItemMacro) {
        self.outer_macro(&item.attrs, item, &item.mac, |walk, item: &ImplItem| {
            walk.visit_impl_item(item);
        });
    }

    fn visit_trait_item_macro(&mut self, item: &'ast TraitItemMacro) {
        self.outer_macro(&item.attrs, item, &item.mac, |walk, item: &TraitItem| {
            walk.visit_trait_item(item);
        });
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        if !is_executable(statement) {
            visit::visit_stmt(self, statement);
            return;
        }
        let attrs = self.expect(attributes::of_statement(statement), statement);
        self.conditional(&attrs, statement, |walk| visit::visit_stmt(walk, statement));
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if !is_conditional(&mac.path) {
            self.names.push(name_of_macro(mac));
            self.macro_functions(mac);
            self.names.pop();
            return;
        }
        for arm in self.expect(arms::arms(mac), mac) {
            let statements = self.expect(arm.statements(), mac);
            self.under(arm.condition, |walk| {
                if walk.in_function && statements.iter().any(is_executable) {
                    walk.piece(arm.span, true);
                }
                for statement in &statements {
                    Visit::visit_stmt(walk, statement);
                }
            });
        }
    }

    /// A macro that picks a type has no code in its arms.
    fn visit_type_macro(&mut self, _: &'ast TypeMacro) {}

    fn visit_expr_closure(&mut self, closure: &'ast ExprClosure) {
        if !self.in_function {
            self.piece(lines(closure), self.is_nested);
        }
        self.body(|walk| visit::visit_expr_closure(walk, closure));
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        self.conditional(&arm.attrs, arm, |walk| visit::visit_arm(walk, arm));
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        self.conditional(&field.attrs, field, |walk| {
            visit::visit_field_value(walk, field);
        });
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        self.visit_expr(&call.func);
        self.parts(&call.args);
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.visit_expr(&call.receiver);
        self.parts(&call.args);
    }

    fn visit_expr_array(&mut self, array: &'ast ExprArray) {
        self.parts(&array.elems);
    }

    fn visit_expr_tuple(&mut self, tuple: &'ast ExprTuple) {
        self.parts(&tuple.elems);
    }
}
