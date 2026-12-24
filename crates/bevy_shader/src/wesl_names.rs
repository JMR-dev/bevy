//! Makes the names used in WESL refer to what they are declared as.
//!
//! wesl 0.6 does the same, but it goes through all names in scope for each one
//! that is used. That takes seconds for a shader with thousands of names.

use bevy_platform::collections::{hash_map::Entry, HashMap};
use wesl::pass::Visit;
use wesl::syntax::{
    Attributes, CaseSelector, CompoundStatement, ContinuingStatement, Expression, ForStatement,
    Function, GlobalDeclaration, Ident, IfStatement, ImportContent, LoopStatement, Statement,
    StatementNode, SwitchStatement, TranslationUnit, TypeExpression,
};

/// Makes each name used in `module` share the identifier of its declaration or
/// import. Names that are built in or declared nowhere keep their own.
pub(crate) fn refer_to_declarations(module: &mut TranslationUnit) {
    let mut scopes = Scopes(vec![HashMap::default()]);
    let mut imports: Vec<_> = module
        .imports
        .iter_mut()
        .map(|import| &mut import.content)
        .collect();
    while let Some(import) = imports.pop() {
        match import {
            ImportContent::Item(item) => {
                scopes.declare(item.rename.as_mut().unwrap_or(&mut item.ident));
            }
            ImportContent::Collection(items) => {
                imports.extend(items.iter_mut().map(|item| &mut item.content));
            }
        }
    }
    for declaration in &mut module.global_declarations {
        match declaration.node_mut() {
            GlobalDeclaration::Declaration(variable) => scopes.declare(&mut variable.ident),
            GlobalDeclaration::TypeAlias(alias) => scopes.declare(&mut alias.ident),
            GlobalDeclaration::Struct(structure) => scopes.declare(&mut structure.ident),
            GlobalDeclaration::Function(function) => scopes.declare(&mut function.ident),
            _ => {}
        }
    }
    for declaration in &mut module.global_declarations {
        match declaration.node_mut() {
            GlobalDeclaration::Function(function) => scopes.refer_in_function(function),
            other => scopes.refer_in(other),
        }
    }
}

/// What the names in scope are declared as, with the innermost scope last.
/// Blocks recurse, but the shader's limits allow only so many inside each other.
struct Scopes(Vec<HashMap<String, Ident>>);

impl Scopes {
    /// Adds a name to the innermost scope. If it is there already, as with two
    /// declarations for different `@if`s, `name` becomes the same identifier.
    fn declare(&mut self, name: &mut Ident) {
        let Some(scope) = self.0.last_mut() else {
            return;
        };
        match scope.entry(name.to_string()) {
            Entry::Occupied(declared) => *name = declared.get().clone(),
            Entry::Vacant(entry) => {
                entry.insert(name.clone());
            }
        }
    }

    /// Makes all names in `code` refer to what is in scope. For code with blocks
    /// or declarations in it, use the functions below.
    fn refer_in(&self, code: &mut impl Visit<TypeExpression>) {
        code.visit_rec_mut(&mut |usage| self.refer(usage));
    }

    fn refer(&self, usage: &mut TypeExpression) {
        // What has a path is in another module.
        if usage.path.is_some() {
            return;
        }
        let declared = {
            let name = usage.ident.name();
            let mut scopes = self.0.iter().rev();
            scopes.find_map(|scope| scope.get(name.as_str()).cloned())
        };
        if let Some(declared) = declared {
            usage.ident = declared;
        }
    }

    fn refer_in_attributes(&self, attributes: &mut Attributes) {
        for attribute in attributes {
            self.refer_in(attribute.node_mut());
        }
    }

    fn refer_in_expression(&self, expression: &mut Expression) {
        self.refer_in(expression);
    }

    fn refer_in_function(&mut self, function: &mut Function) {
        // Without its statements, all that is left is outside the new scope.
        let mut statements = core::mem::take(&mut function.body.statements);
        self.refer_in(function);
        self.in_new_scope(|scopes| {
            for parameter in &mut function.parameters {
                scopes.declare(&mut parameter.ident);
            }
            scopes.refer_in_statements(&mut statements);
        });
        function.body.statements = statements;
    }

    fn in_new_scope(&mut self, refer: impl FnOnce(&mut Self)) {
        self.0.push(HashMap::default());
        refer(self);
        self.0.pop();
    }

    fn refer_in_block(&mut self, block: &mut CompoundStatement) {
        self.refer_in_attributes(&mut block.attributes);
        self.in_new_scope(|scopes| scopes.refer_in_statements(&mut block.statements));
    }

    fn refer_in_statements(&mut self, statements: &mut [StatementNode]) {
        for statement in statements {
            self.refer_in_statement(statement.node_mut());
        }
    }

    fn refer_in_statement(&mut self, statement: &mut Statement) {
        match statement {
            Statement::Compound(block) => self.refer_in_block(block),
            Statement::If(statement) => self.refer_in_if(statement),
            Statement::Switch(statement) => self.refer_in_switch(statement),
            Statement::Loop(statement) => self.refer_in_loop(statement),
            Statement::For(statement) => self.refer_in_for(statement),
            Statement::While(statement) => {
                self.refer_in_attributes(&mut statement.attributes);
                self.refer_in_expression(&mut statement.condition);
                self.refer_in_block(&mut statement.body);
            }
            Statement::Declaration(declaration) => {
                self.refer_in(declaration);
                // Only what comes after can use the new name.
                self.declare(&mut declaration.ident);
            }
            other => self.refer_in(other),
        }
    }

    fn refer_in_if(&mut self, statement: &mut IfStatement) {
        self.refer_in_attributes(&mut statement.attributes);
        self.refer_in_expression(&mut statement.if_clause.expression);
        self.refer_in_block(&mut statement.if_clause.body);
        for clause in &mut statement.else_if_clauses {
            self.refer_in_attributes(&mut clause.attributes);
            self.refer_in_expression(&mut clause.expression);
            self.refer_in_block(&mut clause.body);
        }
        if let Some(clause) = &mut statement.else_clause {
            self.refer_in_attributes(&mut clause.attributes);
            self.refer_in_block(&mut clause.body);
        }
    }

    fn refer_in_switch(&mut self, statement: &mut SwitchStatement) {
        self.refer_in_attributes(&mut statement.attributes);
        self.refer_in_expression(&mut statement.expression);
        self.refer_in_attributes(&mut statement.body_attributes);
        for clause in &mut statement.clauses {
            self.refer_in_attributes(&mut clause.attributes);
            for selector in &mut clause.case_selectors {
                if let CaseSelector::Expression(expression) = selector {
                    self.refer_in_expression(expression);
                }
            }
            self.refer_in_block(&mut clause.body);
        }
    }

    fn refer_in_loop(&mut self, statement: &mut LoopStatement) {
        self.refer_in_attributes(&mut statement.attributes);
        self.refer_in_attributes(&mut statement.body.attributes);
        self.in_new_scope(|scopes| {
            scopes.refer_in_statements(&mut statement.body.statements);
            // This one can use what the body declares.
            if let Some(continuing) = &mut statement.continuing {
                scopes.refer_in_continuing(continuing);
            }
        });
    }

    fn refer_in_continuing(&mut self, statement: &mut ContinuingStatement) {
        self.refer_in_attributes(&mut statement.attributes);
        self.refer_in_attributes(&mut statement.body.attributes);
        self.in_new_scope(|scopes| {
            scopes.refer_in_statements(&mut statement.body.statements);
            if let Some(break_if) = &mut statement.break_if {
                scopes.refer_in_attributes(&mut break_if.attributes);
                scopes.refer_in_expression(&mut break_if.expression);
            }
        });
    }

    fn refer_in_for(&mut self, statement: &mut ForStatement) {
        self.refer_in_attributes(&mut statement.attributes);
        self.in_new_scope(|scopes| {
            if let Some(initializer) = &mut statement.initializer {
                scopes.refer_in_statement(initializer);
            }
            if let Some(condition) = &mut statement.condition {
                scopes.refer_in_expression(condition);
            }
            if let Some(update) = &mut statement.update {
                scopes.refer_in_statement(update);
            }
            scopes.refer_in_block(&mut statement.body);
        });
    }
}
