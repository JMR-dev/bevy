//! Finds mistakes in WESL that can be told without knowing types.
//!
//! wesl 0.6 has the same checks, but its search for declarations that use
//! themselves follows all others again from each one. That takes time cubic in
//! the length of a chain of declarations: minutes for 2,000 of them.

use bevy_platform::collections::{HashMap, HashSet};
use wesl::error::{Diagnostic, Error, ValidateError};
use wesl::pass::{self, Visit};
use wesl::syntax::{
    Expression, ExpressionNode, Function, FunctionCall, GlobalDeclaration, Ident, ImportContent,
    Struct, TranslationUnit, TypeExpression,
};
use wgsl_types::idents::{BUILTIN_CONSTRUCTOR_NAMES, BUILTIN_FUNCTION_NAMES};

type Mistake = Diagnostic<Error>;

/// Checks a module on its own. Its names must refer to its declarations, by
/// [`crate::wesl_names::refer_to_declarations`].
pub(crate) fn validate_module(module: &mut TranslationUnit) -> Result<(), Mistake> {
    check_names(module)?;
    check_duplicates(module)?;
    Declarations::of(module).users_last()?;
    Ok(())
}

/// Checks a shader that is linked from modules.
pub(crate) fn validate_shader(shader: &mut TranslationUnit) -> Result<(), Mistake> {
    check_names(shader)?;
    check_duplicates(shader)?;
    let declarations = Declarations::of(shader);
    let users_last = declarations.users_last()?;
    declarations.check_calls(&users_last)
}

/// Checks that all names in use are declared somewhere. This is wesl's check.
/// It gets one declaration at a time, so that it has no others to follow.
fn check_names(module: &mut TranslationUnit) -> Result<(), Mistake> {
    let mut alone = TranslationUnit::default();
    for declaration in core::mem::take(&mut module.global_declarations) {
        alone.global_declarations.push(declaration);
        pass::validate_wesl(&alone)?;
        module
            .global_declarations
            .append(&mut alone.global_declarations);
    }
    Ok(())
}

/// Checks that no name is declared or imported twice.
fn check_duplicates(module: &TranslationUnit) -> Result<(), Mistake> {
    let mut names = Vec::new();
    let mut imports: Vec<_> = module
        .imports
        .iter()
        .map(|import| &import.content)
        .collect();
    while let Some(import) = imports.pop() {
        match import {
            ImportContent::Item(item) => names.push(item.rename.as_ref().unwrap_or(&item.ident)),
            ImportContent::Collection(items) => {
                imports.extend(items.iter().map(|item| &item.content));
            }
        }
    }
    let declarations = module.global_declarations.iter();
    names.extend(declarations.filter_map(|declaration| declared_name(declaration)));

    let mut unique = HashSet::new();
    for name in names {
        if !unique.insert(name.to_string()) {
            let mistake = ValidateError::Duplicate(name.to_string());
            return Err(Diagnostic::from(mistake).with_declaration(name.to_string()));
        }
    }
    Ok(())
}

/// The name of a declaration. Assertions have none.
pub(crate) fn declared_name(declaration: &GlobalDeclaration) -> Option<&Ident> {
    match declaration {
        GlobalDeclaration::Declaration(variable) => Some(&variable.ident),
        GlobalDeclaration::TypeAlias(alias) => Some(&alias.ident),
        GlobalDeclaration::Struct(structure) => Some(&structure.ident),
        GlobalDeclaration::Function(function) => Some(&function.ident),
        _ => None,
    }
}

/// The declarations of a module that have names.
struct Declarations<'a> {
    module: &'a TranslationUnit,
    named: Vec<(&'a Ident, &'a GlobalDeclaration)>,
    /// Where in `named` each is. Names compare by address, so local ones differ.
    indices: HashMap<&'a Ident, usize>,
}

/// How far a declaration is followed.
#[derive(Clone, Copy, PartialEq)]
enum Followed {
    Not,
    Partly,
    Fully,
}

/// What a call may refer to.
#[derive(Clone, Copy)]
enum Callee<'a> {
    Function(&'a Function),
    Struct(&'a Struct),
    /// Something built in, whose arguments aren't checked.
    BuiltIn,
    NotCallable(&'a Ident),
}

impl<'a> Declarations<'a> {
    fn of(module: &'a TranslationUnit) -> Self {
        let named: Vec<_> = module
            .global_declarations
            .iter()
            .filter_map(|declaration| Some((declared_name(declaration)?, &**declaration)))
            .collect();
        let indices = named
            .iter()
            .enumerate()
            .map(|(index, (name, _))| (*name, index))
            .collect();
        Self {
            module,
            named,
            indices,
        }
    }

    /// The indices of all declarations, each after those it uses. Fails if one
    /// uses itself. Chains can be long, so this doesn't recurse.
    fn users_last(&self) -> Result<Vec<usize>, Mistake> {
        let mut order = Vec::with_capacity(self.named.len());
        let mut followed = vec![Followed::Not; self.named.len()];
        for start in 0..self.named.len() {
            if followed[start] != Followed::Not {
                continue;
            }
            followed[start] = Followed::Partly;
            // The declarations being followed, and what is left of their uses.
            let mut path = vec![(start, self.used_by(start))];
            while let Some((user, uses)) = path.last_mut() {
                let Some(used) = uses.pop() else {
                    followed[*user] = Followed::Fully;
                    order.push(*user);
                    path.pop();
                    continue;
                };
                match followed[used] {
                    Followed::Not => {
                        followed[used] = Followed::Partly;
                        path.push((used, self.used_by(used)));
                    }
                    Followed::Partly => return Err(self.cycle(used, *user)),
                    Followed::Fully => {}
                }
            }
        }
        Ok(order)
    }

    /// The indices of the declarations that one uses.
    fn used_by(&self, user: usize) -> Vec<usize> {
        let mut uses = Vec::new();
        Visit::<TypeExpression>::visit_rec(self.named[user].1, &mut |usage| {
            uses.extend(self.indices.get(&usage.ident));
        });
        uses
    }

    fn cycle(&self, declaration: usize, user: usize) -> Mistake {
        let name = self.named[declaration].0.to_string();
        let mistake = ValidateError::Cycle(name.clone(), self.named[user].0.to_string());
        Diagnostic::from(mistake).with_declaration(name)
    }

    /// Checks that calls are of something callable, with the right number of
    /// arguments. Like wesl, this passes over calls inside other expressions.
    fn check_calls(&self, users_last: &[usize]) -> Result<(), Mistake> {
        let callees = self.callees(users_last);
        for declaration in &self.module.global_declarations {
            let declaration: &GlobalDeclaration = declaration;
            for expression in Visit::<ExpressionNode>::visit(declaration) {
                let Expression::FunctionCall(call) = expression.node() else {
                    continue;
                };
                check_call(call, self.callee(&call.ty.ident, &callees)).map_err(|mistake| {
                    let mut mistake = Diagnostic::from(mistake).with_span(expression.span());
                    mistake.detail.declaration = declared_name(declaration).map(Ident::to_string);
                    mistake
                })?;
            }
        }
        Ok(())
    }

    /// What calls of each declaration refer to. An alias stands for its type,
    /// which must be known before.
    fn callees(&self, users_last: &[usize]) -> Vec<Callee<'a>> {
        let mut callees = vec![Callee::BuiltIn; self.named.len()];
        for &index in users_last {
            let (name, declaration) = self.named[index];
            callees[index] = match declaration {
                GlobalDeclaration::Function(function) => Callee::Function(function),
                GlobalDeclaration::Struct(structure) => Callee::Struct(structure),
                GlobalDeclaration::TypeAlias(alias) if alias.ty.template_args.is_none() => {
                    self.callee(&alias.ty.ident, &callees)
                }
                GlobalDeclaration::TypeAlias(_) => Callee::BuiltIn,
                _ => Callee::NotCallable(name),
            };
        }
        callees
    }

    fn callee<'b>(&self, name: &'b Ident, callees: &[Callee<'b>]) -> Callee<'b> {
        if let Some(&index) = self.indices.get(name) {
            return callees[index];
        }
        let built_in = name.name();
        let mut callable = BUILTIN_FUNCTION_NAMES
            .iter()
            .chain(BUILTIN_CONSTRUCTOR_NAMES);
        if callable.any(|callable| *callable == built_in.as_str()) {
            Callee::BuiltIn
        } else {
            // It's a local variable.
            Callee::NotCallable(name)
        }
    }
}

fn check_call(call: &FunctionCall, callee: Callee) -> Result<(), ValidateError> {
    let given = call.arguments.len();
    let (name, expected) = match callee {
        Callee::Function(function) => (&function.ident, function.parameters.len()),
        // Without arguments, all members are zero.
        Callee::Struct(structure) if given > 0 => (&structure.ident, structure.members.len()),
        Callee::Struct(_) | Callee::BuiltIn => return Ok(()),
        Callee::NotCallable(name) => return Err(ValidateError::NotCallable(name.to_string())),
    };
    if given == expected {
        Ok(())
    } else {
        Err(ValidateError::ParamCount(name.to_string(), expected, given))
    }
}
