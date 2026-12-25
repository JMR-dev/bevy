//! Walks through a parsed file and notes its functions, items and tests.

use super::{attributes, names, tokens, Source, Span};
use quote::ToTokens;
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
    Arm, Attribute, Block, Expr, ExprClosure, File, ImplItemFn, ImplItemMacro, ItemConst, ItemEnum,
    ItemFn, ItemImpl, ItemMacro, ItemMod, ItemStatic, ItemStruct, ItemTrait, ItemUnion, Macro,
    Signature, Stmt, TraitItemFn, TraitItemMacro, Type, TypeMacro,
};

/// Everything about a file but its lines.
pub(super) fn walk(file: &File) -> Source {
    let mut walk = Walk {
        path: Vec::new(),
        in_function: false,
        self_is_never: false,
        source: Source::default(),
    };
    if attributes::is_test_only(&file.attrs) {
        walk.source.tests.push(Span {
            first: 1,
            last: usize::MAX,
        });
    }
    walk.visit_file(file);
    walk.source.pieces.sort_by_key(|span| span.first);
    walk.source
}

struct Walk {
    /// The names of the items around the current one.
    path: Vec<String>,
    /// Whether the code around is in a function or closure. Otherwise only
    /// the compiler runs it, and reports leave it out.
    in_function: bool,
    /// Whether this is an impl for the type `!`.
    self_is_never: bool,
    source: Source,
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
            inside(self);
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
        self.source.pieces.push(Span {
            first: lines(signature).first,
            last: lines(block).last,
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
            self.source.pieces.push(function.span);
        }
    }

    /// Notes code inside a function that has to be in the report if compiled.
    fn conditional(&mut self, span: Span) {
        if self.in_function {
            self.source.pieces.push(span);
        }
    }
}

/// Whether a statement does something. Items are noted by themselves, and a
/// `let` without a value does nothing.
fn is_executable(statement: &Stmt) -> bool {
    match statement {
        Stmt::Item(_) => false,
        Stmt::Local(local) => local.init.is_some(),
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
        self.item(&item.attrs, item, name, |walk| {
            walk.macro_functions(&item.mac);
        });
    }

    fn visit_impl_item_macro(&mut self, item: &'ast ImplItemMacro) {
        let name = format!("{}!", names::compact(&item.mac.path));
        self.item(&item.attrs, item, name, |walk| {
            walk.macro_functions(&item.mac);
        });
    }

    fn visit_trait_item_macro(&mut self, item: &'ast TraitItemMacro) {
        let name = format!("{}!", names::compact(&item.mac.path));
        self.item(&item.attrs, item, name, |walk| {
            walk.macro_functions(&item.mac);
        });
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        if is_executable(statement) {
            let attrs = attributes::of_statement(statement);
            if attributes::is_test_only(&attrs) {
                self.source.tests.push(lines(statement));
                return;
            }
            if attributes::is_conditional(&attrs) {
                self.conditional(lines(statement));
            }
        }
        visit::visit_stmt(self, statement);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        if !tokens::is_conditional(&mac.path) {
            self.path.push(format!("{}!", names::compact(&mac.path)));
            self.macro_functions(mac);
            self.path.pop();
        }
        for arm in tokens::conditional_arms(mac) {
            if arm.statements.iter().any(is_executable) {
                self.conditional(arm.span);
            }
            for statement in &arm.statements {
                Visit::visit_stmt(self, statement);
            }
        }
    }

    /// A macro that picks a type has no code in its arms.
    fn visit_type_macro(&mut self, _: &'ast TypeMacro) {}

    fn visit_expr_closure(&mut self, closure: &'ast ExprClosure) {
        if !self.in_function {
            self.source.pieces.push(lines(closure));
        }
        let was_in_function = core::mem::replace(&mut self.in_function, true);
        visit::visit_expr_closure(self, closure);
        self.in_function = was_in_function;
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        if attributes::is_conditional(&arm.attrs) {
            self.conditional(lines(arm));
        }
        visit::visit_arm(self, arm);
    }
}

fn lines(tokens: &impl ToTokens) -> Span {
    let span = tokens.span();
    Span {
        first: span.start().line,
        last: span.end().line,
    }
}
