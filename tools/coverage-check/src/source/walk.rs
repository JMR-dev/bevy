//! Walks through a parsed file and notes its functions, items and tests.

use super::{
    arms::{self, is_conditional},
    attributes, lines, names, tokens, Piece, Role, Source, Span,
};
use crate::condition::Condition;
use quote::ToTokens;
use syn::{
    parse::Parse,
    visit::{self, Visit},
    Arm, Attribute, Block, Expr, ExprArray, ExprCall, ExprClosure, ExprMethodCall, ExprTuple,
    FieldValue, File, ImplItemFn, ImplItemMacro, ItemConst, ItemEnum, ItemFn, ItemImpl, ItemMacro,
    ItemMod, ItemStatic, ItemStruct, ItemTrait, ItemUnion, Macro, Signature, Stmt, TraitItemFn,
    TraitItemMacro, Type, TypeMacro,
};

/// Everything about a file but its lines and modules, or the line of an error
/// with what is wrong there.
pub(super) fn walk(file: &File) -> Result<Source, (usize, String)> {
    let mut walk = Walk {
        path: Vec::new(),
        conditions: Vec::new(),
        in_function: false,
        self_is_never: false,
        source: Source::default(),
        error: None,
    };
    if attributes::is_test_only(&file.attrs) {
        walk.source.tests.push(Span {
            first: 1,
            last: usize::MAX,
        });
    }
    walk.visit_file(file);
    walk.source.pieces.sort_by_key(|piece| piece.span.first);
    match walk.error {
        Some(error) => Err(error),
        None => Ok(walk.source),
    }
}

struct Walk {
    /// The names of the items around the current one.
    path: Vec<String>,
    /// What has to hold for the current code to be compiled.
    conditions: Vec<Condition>,
    /// Whether the code around is in a function or closure. Otherwise only
    /// the compiler runs it, and reports leave it out.
    in_function: bool,
    /// Whether this is an impl for the type `!`.
    self_is_never: bool,
    source: Source,
    /// The first error. Visiting goes on, but its results are of no use then.
    error: Option<(usize, String)>,
}

impl Walk {
    /// Notes an item, and visits what is inside it unless it's for tests.
    fn item(
        &mut self,
        attrs: &[Attribute],
        item: &impl ToTokens,
        name: String,
        inside: impl FnOnce(&mut Self),
    ) {
        let span = lines(item);
        let was_in_function = core::mem::replace(&mut self.in_function, false);
        self.path.push(name);
        if attributes::is_test_only(attrs) {
            self.source.tests.push(span);
        } else {
            self.source.places.push((span, self.path.join("::")));
            match attributes::condition(attrs) {
                Some(condition) => self.under(condition, inside),
                None => inside(self),
            }
        }
        self.path.pop();
        self.in_function = was_in_function;
    }

    /// Notes that a function has to be in the report. Its attributes don't
    /// count, since a macro there may have lines of its own.
    fn function(&mut self, signature: &Signature, block: &Block) {
        self.in_function = true;
        // The compiler leaves out a function that does nothing after it got a
        // value which can't exist.
        let needs_never = self.self_is_never && signature.receiver().is_some();
        if needs_never || is_empty_match(block) {
            return;
        }
        let span = Span {
            first: lines(signature).first,
            last: lines(block).last,
        };
        self.piece(span, Role::Whole);
    }

    /// Notes code that a report has to mention if it was compiled.
    fn piece(&mut self, span: Span, role: Role) {
        self.source.pieces.push(Piece {
            span,
            condition: Condition::All(self.conditions.clone()),
            role,
        });
    }

    /// Visits code that is only compiled under a condition.
    fn under(&mut self, condition: Condition, inside: impl FnOnce(&mut Self)) {
        self.conditions.push(condition);
        inside(self);
        self.conditions.pop();
    }

    /// Notes a macro outside of functions, whose arms hold items of the kind
    /// `T` if it is conditional.
    fn outer_macro<T: Parse>(
        &mut self,
        attrs: &[Attribute],
        item: &impl ToTokens,
        name: String,
        mac: &Macro,
        visit: impl Fn(&mut Self, &T),
    ) {
        self.item(attrs, item, name.clone(), |walk| {
            if !is_conditional(&mac.path) {
                walk.macro_functions(mac);
                return;
            }
            for arm in arms::arms(mac) {
                let items = arm.items();
                let items = walk.expect(items.map_err(|error| in_macro(&name, &error)));
                walk.under(arm.condition, |walk| {
                    items.iter().for_each(|item| visit(walk, item));
                });
            }
        });
    }

    /// Notes the functions in a macro's definition or arguments.
    fn macro_functions(&mut self, mac: &Macro) {
        if tokens::is_quoting(&mac.path) {
            return;
        }
        for function in tokens::functions(mac.tokens.clone()) {
            if function.is_test {
                self.source.tests.push(function.span);
                continue;
            }
            let name = format!("{}::{}", self.path.join("::"), function.name);
            self.source.places.push((function.span, name));
            // The macro may have conditions of its own.
            self.under(Condition::unknown(), |walk| {
                walk.piece(function.span, Role::Whole);
            });
        }
    }

    /// The value, or an empty one after noting the error.
    fn expect<T: Default>(&mut self, result: Result<T, (usize, String)>) -> T {
        result.unwrap_or_else(|error| {
            self.error.get_or_insert(error);
            T::default()
        })
    }

    /// Notes code under the condition of its attributes, if it has one, and
    /// visits it.
    fn conditional(
        &mut self,
        attrs: &[Attribute],
        code: &impl ToTokens,
        role: Role,
        inside: impl FnOnce(&mut Self),
    ) {
        if attributes::is_test_only(attrs) {
            self.source.tests.push(lines(code));
            return;
        }
        let Some(condition) = attributes::condition(attrs) else {
            inside(self);
            return;
        };
        self.under(condition, |walk| {
            if walk.in_function {
                walk.piece(lines(code), role);
            }
            inside(walk);
        });
    }

    /// Visits the arguments of a call, or the elements of an array or tuple,
    /// any of which can have a condition.
    fn parts<'a>(&mut self, parts: impl IntoIterator<Item = &'a Expr>) {
        for part in parts {
            let attrs = self.attributes(part);
            self.conditional(&attrs, part, Role::Part, |walk| {
                Visit::visit_expr(walk, part);
            });
        }
    }

    /// The attributes before a statement or expression.
    fn attributes(&mut self, code: &impl ToTokens) -> Vec<Attribute> {
        let attrs = attributes::before(code);
        self.expect(attrs.map_err(|error| (lines(code).first, error.to_string())))
    }
}

/// Says in which macro an error is.
fn in_macro(name: &str, (line, error): &(usize, syn::Error)) -> (usize, String) {
    (*line, format!("`{name}`: {error}"))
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

/// Whether a function does nothing but `match value {}`.
fn is_empty_match(block: &Block) -> bool {
    match block.stmts.as_slice() {
        [Stmt::Expr(Expr::Match(only), _)] => only.arms.is_empty(),
        _ => false,
    }
}

impl<'ast> Visit<'ast> for Walk {
    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if item.content.is_some() {
            self.item(&item.attrs, item, item.ident.to_string(), |walk| {
                visit::visit_item_mod(walk, item);
            });
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.item(&item.attrs, item, item.sig.ident.to_string(), |walk| {
            walk.function(&item.sig, &item.block);
            visit::visit_item_fn(walk, item);
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.item(&item.attrs, item, item.sig.ident.to_string(), |walk| {
            walk.function(&item.sig, &item.block);
            visit::visit_impl_item_fn(walk, item);
        });
    }

    fn visit_trait_item_fn(&mut self, item: &'ast TraitItemFn) {
        self.item(&item.attrs, item, item.sig.ident.to_string(), |walk| {
            if let Some(block) = &item.default {
                walk.function(&item.sig, block);
            }
            visit::visit_trait_item_fn(walk, item);
        });
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        let is_never = matches!(*item.self_ty, Type::Never(_));
        let outer = core::mem::replace(&mut self.self_is_never, is_never);
        self.item(&item.attrs, item, names::of_impl(item), |walk| {
            visit::visit_item_impl(walk, item);
        });
        self.self_is_never = outer;
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        self.item(&item.attrs, item, item.ident.to_string(), |walk| {
            visit::visit_item_trait(walk, item);
        });
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        self.item(&item.attrs, item, item.ident.to_string(), |_| {});
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.item(&item.attrs, item, item.ident.to_string(), |_| {});
    }

    fn visit_item_union(&mut self, item: &'ast ItemUnion) {
        self.item(&item.attrs, item, item.ident.to_string(), |_| {});
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        self.item(&item.attrs, item, item.ident.to_string(), |walk| {
            visit::visit_item_const(walk, item);
        });
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        self.item(&item.attrs, item, item.ident.to_string(), |walk| {
            visit::visit_item_static(walk, item);
        });
    }

    fn visit_item_macro(&mut self, item: &'ast ItemMacro) {
        let name = match &item.ident {
            Some(name) => format!("{name}!"),
            None => format!("{}!", names::compact(&item.mac.path)),
        };
        self.outer_macro(&item.attrs, item, name, &item.mac, |walk, item| {
            Visit::visit_item(walk, item);
        });
    }

    fn visit_impl_item_macro(&mut self, item: &'ast ImplItemMacro) {
        let name = format!("{}!", names::compact(&item.mac.path));
        self.outer_macro(&item.attrs, item, name, &item.mac, |walk, item| {
            Visit::visit_impl_item(walk, item);
        });
    }

    fn visit_trait_item_macro(&mut self, item: &'ast TraitItemMacro) {
        let name = format!("{}!", names::compact(&item.mac.path));
        self.outer_macro(&item.attrs, item, name, &item.mac, |walk, item| {
            Visit::visit_trait_item(walk, item);
        });
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        if !is_executable(statement) {
            visit::visit_stmt(self, statement);
            return;
        }
        let attrs = self.attributes(statement);
        self.conditional(&attrs, statement, Role::Inner, |walk| {
            visit::visit_stmt(walk, statement);
        });
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        let name = format!("{}!", names::compact(&mac.path));
        if !is_conditional(&mac.path) {
            self.path.push(name);
            self.macro_functions(mac);
            self.path.pop();
            return;
        }
        for arm in arms::arms(mac) {
            let statements = arm.statements();
            let statements = self.expect(statements.map_err(|error| in_macro(&name, &error)));
            self.under(arm.condition, |walk| {
                if walk.in_function && statements.iter().any(is_executable) {
                    walk.piece(arm.span, Role::Inner);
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
            self.piece(lines(closure), Role::Whole);
        }
        let was_in_function = core::mem::replace(&mut self.in_function, true);
        visit::visit_expr_closure(self, closure);
        self.in_function = was_in_function;
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        self.conditional(&arm.attrs, arm, Role::Inner, |walk| {
            visit::visit_arm(walk, arm);
        });
    }

    fn visit_field_value(&mut self, field: &'ast FieldValue) {
        self.conditional(&field.attrs, field, Role::Part, |walk| {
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
