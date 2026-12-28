use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::compiler::domain::entities::ast::{
    ASTNode, EnumVariantDef, Expression, FunctionContracts, MatchArm, MatchPattern, Program,
    Spanned, StructMethod,
};
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::compiler::ports::source_reader::SourceReader;
use crate::compiler::services::lexer_service::LexerService;
use crate::compiler::services::parser_service::ParserService;

#[derive(Debug, Clone)]
struct LoadedModule {
    id: usize,
    exports_fns: HashSet<String>,
    exports_vars: HashSet<String>,
    exports_structs: HashSet<String>,
    exports_enums: HashSet<String>,
}

struct ModuleRewriter {
    modules: HashMap<String, LoadedModule>,
    fn_map: HashMap<String, String>,
    var_map: HashMap<String, String>,
    struct_map: HashMap<String, String>,
    module_prefix: Option<String>,
}

/// Resolves `import` / `from ... import ...` dependencies via `SourceReader`
/// with cycle detection, single-load caching, and collision-free symbol linking.
pub struct ModuleLinker<'a> {
    source_reader: &'a dyn SourceReader,
    lexer: &'a LexerService,
    parser: &'a ParserService,
    visiting: Vec<String>,
    loaded: HashMap<String, LoadedModule>,
    next_module_id: usize,
    emitted_statements: Vec<Spanned<ASTNode>>,
}

impl<'a> ModuleLinker<'a> {
    pub fn new(
        source_reader: &'a dyn SourceReader,
        lexer: &'a LexerService,
        parser: &'a ParserService,
    ) -> Self {
        Self {
            source_reader,
            lexer,
            parser,
            visiting: Vec::new(),
            loaded: HashMap::new(),
            next_module_id: 0,
            emitted_statements: Vec::new(),
        }
    }

    /// Resolves and links all transitive module imports into a single flat `Program`.
    pub fn link_program(
        mut self,
        entry_path: Option<&str>,
        entry_program: Program,
    ) -> Result<Program, CompileError> {
        let entry_key = entry_path.map(normalize_path_str);
        if let Some(key) = &entry_key {
            self.visiting.push(key.clone());
        }

        let entry_stmts = self.process_unit(entry_path, entry_program, None)?;
        if entry_key.is_some() {
            self.visiting.pop();
        }

        let mut all = self.emitted_statements;
        all.extend(entry_stmts);
        Ok(Program { statements: all })
    }

    fn load_module(
        &mut self,
        importer_path: Option<&str>,
        module_path: &[String],
        import_span: Option<crate::compiler::domain::entities::token::Span>,
    ) -> Result<LoadedModule, CompileError> {
        let canonical = resolve_module_location(importer_path, module_path);

        if self.visiting.contains(&canonical) {
            return Err(CompileError::type_error(
                format!(
                    "Circular import detected: {} -> {}.",
                    self.visiting.join(" -> "),
                    canonical
                ),
                import_span,
            ));
        }

        if let Some(cached) = self.loaded.get(&canonical) {
            return Ok(cached.clone());
        }

        let source = self.source_reader.read_source(&canonical).map_err(|err| match err {
            CompileError::SourceRead(msg) => CompileError::type_error(
                format!(
                    "Cannot import module '{}': {}",
                    module_path.join("."),
                    msg
                ),
                import_span,
            ),
            other => other,
        })?;

        let tokens = self.lexer.tokenize_spanned(&source)?;
        let program = self.parser.parse_spanned_program(&tokens)?;

        self.visiting.push(canonical.clone());
        let module_id = self.next_module_id;
        self.next_module_id += 1;

        let (exports_fns, exports_vars, exports_structs, exports_enums) =
            collect_top_level_exports(&program.statements);
        let rewritten = self.process_unit(Some(&canonical), program, Some(module_id))?;
        self.visiting.pop();

        self.emitted_statements.extend(rewritten);
        let info = LoadedModule {
            id: module_id,
            exports_fns,
            exports_vars,
            exports_structs,
            exports_enums,
        };
        self.loaded.insert(canonical, info.clone());
        Ok(info)
    }

    fn process_unit(
        &mut self,
        unit_path: Option<&str>,
        program: Program,
        module_id: Option<usize>,
    ) -> Result<Vec<Spanned<ASTNode>>, CompileError> {
        let mut imported_modules: HashMap<String, LoadedModule> = HashMap::new();
        let mut fn_map: HashMap<String, String> = HashMap::new();
        let mut var_map: HashMap<String, String> = HashMap::new();
        let mut struct_map: HashMap<String, String> = HashMap::new();

        if let Some(id) = module_id {
            let (own_fns, own_vars, own_structs, own_enums) =
                collect_top_level_exports(&program.statements);
            for fn_name in own_fns {
                fn_map.insert(fn_name.clone(), mangle(id, &fn_name));
            }
            for var_name in own_vars {
                var_map.insert(var_name.clone(), mangle(id, &var_name));
            }
            for s_name in own_structs {
                let mangled = mangle(id, &s_name);
                struct_map.insert(s_name.clone(), mangled.clone());
                fn_map.insert(s_name, mangled);
            }
            for e_name in own_enums {
                let mangled = mangle(id, &e_name);
                struct_map.insert(e_name.clone(), mangled.clone());
                var_map.insert(e_name, mangled);
            }
        }

        let mut remaining_stmts = Vec::new();
        for stmt in program.statements {
            if let ASTNode::Import {
                module_path,
                alias,
                names,
            } = &stmt.node
            {
                let loaded = self.load_module(unit_path, module_path, stmt.span)?;
                match names {
                    None => {
                        let bind_name = alias.clone().unwrap_or_else(|| {
                            module_path
                                .last()
                                .cloned()
                                .expect("module path is non-empty")
                        });
                        imported_modules.insert(bind_name, loaded);
                    }
                    Some(items) => {
                        for (orig_name, opt_alias) in items {
                            let local_name = opt_alias.as_ref().unwrap_or(orig_name).clone();
                            if loaded.exports_fns.contains(orig_name) {
                                fn_map.insert(local_name, mangle(loaded.id, orig_name));
                            } else if loaded.exports_vars.contains(orig_name) {
                                var_map.insert(local_name, mangle(loaded.id, orig_name));
                            } else if loaded.exports_structs.contains(orig_name) {
                                let mangled = mangle(loaded.id, orig_name);
                                struct_map.insert(local_name.clone(), mangled.clone());
                                fn_map.insert(local_name, mangled);
                            } else if loaded.exports_enums.contains(orig_name) {
                                let mangled = mangle(loaded.id, orig_name);
                                struct_map.insert(local_name.clone(), mangled.clone());
                                var_map.insert(local_name, mangled);
                            } else {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Cannot import name '{}' from module '{}'.",
                                        orig_name,
                                        module_path.join(".")
                                    ),
                                    stmt.span,
                                ));
                            }
                        }
                    }
                }
            } else {
                remaining_stmts.push(stmt);
            }
        }

        let mut rewriter = ModuleRewriter {
            modules: imported_modules,
            fn_map,
            var_map,
            struct_map,
            module_prefix: module_id.map(|id| format!("__m{}__", id)),
        };
        rewriter.rewrite_top_level(remaining_stmts)
    }
}

impl ModuleRewriter {
    fn rewrite_top_level(
        &mut self,
        stmts: Vec<Spanned<ASTNode>>,
    ) -> Result<Vec<Spanned<ASTNode>>, CompileError> {
        let mut out = Vec::with_capacity(stmts.len());
        let empty_shadow: HashSet<String> = HashSet::new();
        for stmt in stmts {
            out.push(self.rewrite_stmt(stmt, &empty_shadow, true)?);
        }
        Ok(out)
    }

    fn rewrite_block(
        &mut self,
        stmts: Vec<Spanned<ASTNode>>,
        shadowed: &HashSet<String>,
    ) -> Result<Vec<Spanned<ASTNode>>, CompileError> {
        let mut out = Vec::with_capacity(stmts.len());
        for stmt in stmts {
            out.push(self.rewrite_stmt(stmt, shadowed, false)?);
        }
        Ok(out)
    }

    fn resolve_var_name(&self, name: &str, shadowed: &HashSet<String>) -> String {
        if !shadowed.contains(name) {
            if let Some(mangled) = self.var_map.get(name) {
                return mangled.clone();
            }
        }
        name.to_string()
    }

    fn rewrite_stmt(
        &mut self,
        stmt: Spanned<ASTNode>,
        shadowed: &HashSet<String>,
        is_top_level: bool,
    ) -> Result<Spanned<ASTNode>, CompileError> {
        let span = stmt.span;
        let node = match stmt.node {
            ASTNode::Import { .. } => {
                return Err(CompileError::type_error(
                    "import statements are only allowed at module top level.",
                    span,
                ));
            }
            ASTNode::PrintStatement(expr) => {
                ASTNode::PrintStatement(Box::new(self.rewrite_expr(*expr, shadowed)?))
            }
            ASTNode::ExpressionStatement(expr) => {
                ASTNode::ExpressionStatement(Box::new(self.rewrite_expr(*expr, shadowed)?))
            }
            ASTNode::Assignment {
                name,
                var_type,
                value,
            } => {
                let rewritten_val = self.rewrite_expr(value, shadowed)?;
                let renamed = if is_top_level {
                    if let Some(prefix) = &self.module_prefix {
                        format!("{}{}", prefix, name)
                    } else {
                        name
                    }
                } else {
                    name
                };
                ASTNode::Assignment {
                    name: renamed,
                    var_type: rewrite_type_str(&var_type, &self.struct_map),
                    value: rewritten_val,
                }
            }
            ASTNode::Reassignment { name, op, value } => {
                let renamed = self.resolve_var_name(&name, shadowed);
                ASTNode::Reassignment {
                    name: renamed,
                    op,
                    value: self.rewrite_expr(value, shadowed)?,
                }
            }
            ASTNode::IndexReassignment {
                target,
                index,
                op,
                value,
            } => ASTNode::IndexReassignment {
                target: self.rewrite_expr(target, shadowed)?,
                index: self.rewrite_expr(index, shadowed)?,
                op,
                value: self.rewrite_expr(value, shadowed)?,
            },
            ASTNode::FieldReassignment {
                target,
                field,
                op,
                value,
            } => ASTNode::FieldReassignment {
                target: self.rewrite_expr(target, shadowed)?,
                field,
                op,
                value: self.rewrite_expr(value, shadowed)?,
            },
            ASTNode::StructDef {
                name,
                fields,
                invariants,
                methods,
            } => {
                if !is_top_level {
                    return Err(CompileError::type_error(
                        "struct definitions are only allowed at module top level.",
                        span,
                    ));
                }
                let mut field_shadow: HashSet<String> = HashSet::new();
                let mut new_fields = Vec::with_capacity(fields.len());
                for mut f in fields {
                    field_shadow.insert(f.name.clone());
                    f.var_type = rewrite_type_str(&f.var_type, &self.struct_map);
                    new_fields.push(f);
                }
                let mut new_invariants = Vec::with_capacity(invariants.len());
                for inv in invariants {
                    new_invariants.push(self.rewrite_expr(inv, &field_shadow)?);
                }
                let mut new_methods = Vec::with_capacity(methods.len());
                for method in methods {
                    let mut m_shadow: HashSet<String> = HashSet::new();
                    m_shadow.insert("self".to_string());
                    for p in &method.params {
                        m_shadow.insert(p.name.clone());
                    }
                    collect_local_assignments(&method.body, &mut m_shadow);

                    let mut contract_shadow = m_shadow.clone();
                    if method.return_type.is_some() {
                        contract_shadow.insert("result".to_string());
                    }
                    let mut new_req = Vec::with_capacity(method.contracts.requires.len());
                    for r in method.contracts.requires {
                        new_req.push(self.rewrite_expr(r, &contract_shadow)?);
                    }
                    let mut new_ens = Vec::with_capacity(method.contracts.ensures.len());
                    for e in method.contracts.ensures {
                        new_ens.push(self.rewrite_expr(e, &contract_shadow)?);
                    }
                    let new_body = self.rewrite_block(method.body, &m_shadow)?;
                    let mut rewritten_params = Vec::with_capacity(method.params.len());
                    for mut p in method.params {
                        p.var_type = rewrite_type_str(&p.var_type, &self.struct_map);
                        rewritten_params.push(p);
                    }
                    let rewritten_ret = method
                        .return_type
                        .map(|rt| rewrite_type_str(&rt, &self.struct_map));
                    new_methods.push(StructMethod {
                        name: method.name,
                        params: rewritten_params,
                        return_type: rewritten_ret,
                        contracts: FunctionContracts {
                            requires: new_req,
                            ensures: new_ens,
                        },
                        body: new_body,
                    });
                }
                let renamed = if let Some(prefix) = &self.module_prefix {
                    format!("{}{}", prefix, name)
                } else {
                    name
                };
                ASTNode::StructDef {
                    name: renamed,
                    fields: new_fields,
                    invariants: new_invariants,
                    methods: new_methods,
                }
            }
            ASTNode::EnumDef { name, variants } => {
                if !is_top_level {
                    return Err(CompileError::type_error(
                        "enum definitions are only allowed at module top level.",
                        span,
                    ));
                }
                let new_variants = variants
                    .into_iter()
                    .map(|v| EnumVariantDef {
                        name: v.name,
                        payload_types: v
                            .payload_types
                            .into_iter()
                            .map(|pt| rewrite_type_str(&pt, &self.struct_map))
                            .collect(),
                    })
                    .collect();
                let renamed = if let Some(prefix) = &self.module_prefix {
                    format!("{}{}", prefix, name)
                } else {
                    name
                };
                ASTNode::EnumDef {
                    name: renamed,
                    variants: new_variants,
                }
            }
            ASTNode::Match { subject, arms } => {
                let new_subject = self.rewrite_expr(subject, shadowed)?;
                let mut new_arms = Vec::with_capacity(arms.len());
                for arm in arms {
                    let mut arm_shadow = shadowed.clone();
                    let new_pattern = match arm.pattern {
                        MatchPattern::EnumVariant {
                            enum_name,
                            variant,
                            bindings,
                        } => {
                            let resolved_enum = if !shadowed.contains(&enum_name) {
                                self.var_map.get(&enum_name).cloned().unwrap_or(enum_name)
                            } else {
                                enum_name
                            };
                            for b in &bindings {
                                if b != "_" {
                                    arm_shadow.insert(b.clone());
                                }
                            }
                            MatchPattern::EnumVariant {
                                enum_name: resolved_enum,
                                variant,
                                bindings,
                            }
                        }
                        MatchPattern::Some { ref binding }
                        | MatchPattern::Ok { ref binding }
                        | MatchPattern::Err { ref binding } => {
                            if binding != "_" {
                                arm_shadow.insert(binding.clone());
                            }
                            arm.pattern
                        }
                        other => other,
                    };
                    let new_body = self.rewrite_block(arm.body, &arm_shadow)?;
                    new_arms.push(MatchArm {
                        pattern: new_pattern,
                        body: new_body,
                        span: arm.span,
                    });
                }
                ASTNode::Match {
                    subject: new_subject,
                    arms: new_arms,
                }
            }
            ASTNode::If {
                branches,
                else_body,
            } => {
                let mut new_branches = Vec::with_capacity(branches.len());
                for (cond, body) in branches {
                    new_branches.push((
                        self.rewrite_expr(cond, shadowed)?,
                        self.rewrite_block(body, shadowed)?,
                    ));
                }
                let new_else = match else_body {
                    Some(b) => Some(self.rewrite_block(b, shadowed)?),
                    None => None,
                };
                ASTNode::If {
                    branches: new_branches,
                    else_body: new_else,
                }
            }
            ASTNode::While { condition, body } => ASTNode::While {
                condition: self.rewrite_expr(condition, shadowed)?,
                body: self.rewrite_block(body, shadowed)?,
            },
            ASTNode::ForRange {
                var_name,
                args,
                body,
            } => {
                let mut new_args = Vec::with_capacity(args.len());
                for arg in args {
                    new_args.push(self.rewrite_expr(arg, shadowed)?);
                }
                ASTNode::ForRange {
                    var_name: self.resolve_var_name(&var_name, shadowed),
                    args: new_args,
                    body: self.rewrite_block(body, shadowed)?,
                }
            }
            ASTNode::ForEach {
                var_name,
                iterable,
                body,
            } => ASTNode::ForEach {
                var_name: self.resolve_var_name(&var_name, shadowed),
                iterable: self.rewrite_expr(iterable, shadowed)?,
                body: self.rewrite_block(body, shadowed)?,
            },
            ASTNode::FunctionDef {
                name,
                params,
                return_type,
                contracts,
                body,
            } => {
                let mut fn_shadow: HashSet<String> = HashSet::new();
                for p in &params {
                    fn_shadow.insert(p.name.clone());
                }
                collect_local_assignments(&body, &mut fn_shadow);

                let mut contract_shadow = fn_shadow.clone();
                if return_type.is_some() {
                    contract_shadow.insert("result".to_string());
                }

                let mut new_req = Vec::with_capacity(contracts.requires.len());
                for r in contracts.requires {
                    new_req.push(self.rewrite_expr(r, &contract_shadow)?);
                }
                let mut new_ens = Vec::with_capacity(contracts.ensures.len());
                for e in contracts.ensures {
                    new_ens.push(self.rewrite_expr(e, &contract_shadow)?);
                }

                let new_body = self.rewrite_block(body, &fn_shadow)?;
                let renamed = if is_top_level {
                    if let Some(prefix) = &self.module_prefix {
                        format!("{}{}", prefix, name)
                    } else {
                        name
                    }
                } else {
                    name
                };
                let mut rewritten_params = Vec::with_capacity(params.len());
                for mut p in params {
                    p.var_type = rewrite_type_str(&p.var_type, &self.struct_map);
                    rewritten_params.push(p);
                }
                let rewritten_ret = return_type.map(|rt| rewrite_type_str(&rt, &self.struct_map));
                ASTNode::FunctionDef {
                    name: renamed,
                    params: rewritten_params,
                    return_type: rewritten_ret,
                    contracts: FunctionContracts {
                        requires: new_req,
                        ensures: new_ens,
                    },
                    body: new_body,
                }
            }
            ASTNode::Assert { condition, message } => ASTNode::Assert {
                condition: self.rewrite_expr(condition, shadowed)?,
                message: match message {
                    Some(m) => Some(self.rewrite_expr(m, shadowed)?),
                    None => None,
                },
            },
            ASTNode::Return(expr) => ASTNode::Return(match expr {
                Some(e) => Some(self.rewrite_expr(e, shadowed)?),
                None => None,
            }),
            other @ (ASTNode::Break | ASTNode::Continue | ASTNode::Pass) => other,
        };
        Ok(Spanned::new(node, span))
    }

    fn rewrite_expr(
        &mut self,
        expr: Spanned<Expression>,
        shadowed: &HashSet<String>,
    ) -> Result<Spanned<Expression>, CompileError> {
        let span = expr.span;
        let node = match expr.node {
            Expression::Variable(name) => {
                Expression::Variable(self.resolve_var_name(&name, shadowed))
            }
            other @ (Expression::StringLiteral(_)
            | Expression::IntLiteral(_)
            | Expression::FloatLiteral(_)
            | Expression::BoolLiteral(_)
            | Expression::NoneLiteral) => other,
            Expression::ListLiteral(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.rewrite_expr(item, shadowed)?);
                }
                Expression::ListLiteral(out)
            }
            Expression::DictLiteral(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    out.push((
                        self.rewrite_expr(k, shadowed)?,
                        self.rewrite_expr(v, shadowed)?,
                    ));
                }
                Expression::DictLiteral(out)
            }
            Expression::Index { target, index } => Expression::Index {
                target: Box::new(self.rewrite_expr(*target, shadowed)?),
                index: Box::new(self.rewrite_expr(*index, shadowed)?),
            },
            Expression::Slice {
                target,
                start,
                end,
                step,
            } => Expression::Slice {
                target: Box::new(self.rewrite_expr(*target, shadowed)?),
                start: match start {
                    Some(e) => Some(Box::new(self.rewrite_expr(*e, shadowed)?)),
                    None => None,
                },
                end: match end {
                    Some(e) => Some(Box::new(self.rewrite_expr(*e, shadowed)?)),
                    None => None,
                },
                step: match step {
                    Some(e) => Some(Box::new(self.rewrite_expr(*e, shadowed)?)),
                    None => None,
                },
            },
            Expression::Unary { op, operand } => Expression::Unary {
                op,
                operand: Box::new(self.rewrite_expr(*operand, shadowed)?),
            },
            Expression::Binary { op, left, right } => Expression::Binary {
                op,
                left: Box::new(self.rewrite_expr(*left, shadowed)?),
                right: Box::new(self.rewrite_expr(*right, shadowed)?),
            },
            Expression::Comparison { left, comparisons } => {
                let mut out_cmp = Vec::with_capacity(comparisons.len());
                for (op, rhs) in comparisons {
                    out_cmp.push((op, self.rewrite_expr(rhs, shadowed)?));
                }
                Expression::Comparison {
                    left: Box::new(self.rewrite_expr(*left, shadowed)?),
                    comparisons: out_cmp,
                }
            }
            Expression::BuiltinCall { func, args } => {
                let mut out_args = Vec::with_capacity(args.len());
                for a in args {
                    out_args.push(self.rewrite_expr(a, shadowed)?);
                }
                Expression::BuiltinCall {
                    func,
                    args: out_args,
                }
            }
            Expression::FunctionCall { name, args } => {
                let mut out_args = Vec::with_capacity(args.len());
                for a in args {
                    out_args.push(self.rewrite_expr(a, shadowed)?);
                }
                let resolved_name = self.fn_map.get(&name).cloned().unwrap_or(name);
                Expression::FunctionCall {
                    name: resolved_name,
                    args: out_args,
                }
            }
            Expression::MemberAccess { object, member } => {
                if let Expression::Variable(alias) = &object.node {
                    if !shadowed.contains(alias) {
                        if let Some(module) = self.modules.get(alias) {
                            if module.exports_vars.contains(&member)
                                || module.exports_enums.contains(&member)
                            {
                                return Ok(Spanned::new(
                                    Expression::Variable(mangle(module.id, &member)),
                                    span,
                                ));
                            } else if module.exports_fns.contains(&member) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Module function '{}.{}' must be called with '()'.",
                                        alias, member
                                    ),
                                    span,
                                ));
                            } else {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Module '{}' has no attribute '{}'.",
                                        alias, member
                                    ),
                                    span,
                                ));
                            }
                        }
                    }
                }
                Expression::MemberAccess {
                    object: Box::new(self.rewrite_expr(*object, shadowed)?),
                    member,
                }
            }
            Expression::MethodCall {
                object,
                method,
                args,
            } => {
                let mut out_args = Vec::with_capacity(args.len());
                for a in args {
                    out_args.push(self.rewrite_expr(a, shadowed)?);
                }
                if let Expression::Variable(alias) = &object.node {
                    if !shadowed.contains(alias) {
                        if let Some(module) = self.modules.get(alias) {
                            if module.exports_fns.contains(&method)
                                || module.exports_structs.contains(&method)
                            {
                                return Ok(Spanned::new(
                                    Expression::FunctionCall {
                                        name: mangle(module.id, &method),
                                        args: out_args,
                                    },
                                    span,
                                ));
                            } else {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Module '{}' has no function '{}'.",
                                        alias, method
                                    ),
                                    span,
                                ));
                            }
                        }
                    }
                }
                Expression::MethodCall {
                    object: Box::new(self.rewrite_expr(*object, shadowed)?),
                    method,
                    args: out_args,
                }
            }
        };
        Ok(Spanned::new(node, span))
    }
}

fn mangle(module_id: usize, name: &str) -> String {
    format!("__m{}__{}", module_id, name)
}

fn collect_top_level_exports(
    statements: &[Spanned<ASTNode>],
) -> (
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
    HashSet<String>,
) {
    let mut fns = HashSet::new();
    let mut vars = HashSet::new();
    let mut structs = HashSet::new();
    let mut enums = HashSet::new();
    for stmt in statements {
        match &stmt.node {
            ASTNode::FunctionDef { name, .. } => {
                fns.insert(name.clone());
            }
            ASTNode::Assignment { name, .. } => {
                vars.insert(name.clone());
            }
            ASTNode::StructDef { name, .. } => {
                structs.insert(name.clone());
            }
            ASTNode::EnumDef { name, .. } => {
                enums.insert(name.clone());
            }
            _ => {}
        }
    }
    (fns, vars, structs, enums)
}

fn rewrite_type_str(raw: &str, struct_map: &HashMap<String, String>) -> String {
    let trimmed = raw.trim();
    if let Some(mapped) = struct_map.get(trimmed) {
        return mapped.clone();
    }
    if let Some(rest) = trimmed
        .strip_prefix("list[")
        .and_then(|r| r.strip_suffix(']'))
    {
        return format!("list[{}]", rewrite_type_str(rest, struct_map));
    }
    if let Some(rest) = trimmed
        .strip_prefix("Option[")
        .and_then(|r| r.strip_suffix(']'))
    {
        return format!("Option[{}]", rewrite_type_str(rest, struct_map));
    }
    if let Some(rest) = trimmed
        .strip_prefix("Result[")
        .and_then(|r| r.strip_suffix(']'))
    {
        let mut depth = 0usize;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    let ok_t = rewrite_type_str(&rest[..idx], struct_map);
                    let err_t = rewrite_type_str(&rest[idx + 1..], struct_map);
                    return format!("Result[{}, {}]", ok_t, err_t);
                }
                _ => {}
            }
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix("dict[")
        .and_then(|r| r.strip_suffix(']'))
    {
        let mut depth = 0usize;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    let k = rewrite_type_str(&rest[..idx], struct_map);
                    let v = rewrite_type_str(&rest[idx + 1..], struct_map);
                    return format!("dict[{}, {}]", k, v);
                }
                _ => {}
            }
        }
    }
    trimmed.to_string()
}

fn collect_local_assignments(statements: &[Spanned<ASTNode>], out: &mut HashSet<String>) {
    for stmt in statements {
        match &stmt.node {
            ASTNode::Assignment { name, .. } => {
                out.insert(name.clone());
            }
            ASTNode::ForRange { var_name, body, .. }
            | ASTNode::ForEach { var_name, body, .. } => {
                out.insert(var_name.clone());
                collect_local_assignments(body, out);
            }
            ASTNode::If {
                branches,
                else_body,
            } => {
                for (_, branch_body) in branches {
                    collect_local_assignments(branch_body, out);
                }
                if let Some(e) = else_body {
                    collect_local_assignments(e, out);
                }
            }
            ASTNode::While { body, .. } => collect_local_assignments(body, out),
            ASTNode::Match { arms, .. } => {
                for arm in arms {
                    match &arm.pattern {
                        MatchPattern::EnumVariant { bindings, .. } => {
                            for b in bindings {
                                if b != "_" {
                                    out.insert(b.clone());
                                }
                            }
                        }
                        MatchPattern::Some { binding }
                        | MatchPattern::Ok { binding }
                        | MatchPattern::Err { binding } => {
                            if binding != "_" {
                                out.insert(binding.clone());
                            }
                        }
                        _ => {}
                    }
                    collect_local_assignments(&arm.body, out);
                }
            }
            _ => {}
        }
    }
}

fn resolve_module_location(importer_path: Option<&str>, module_path: &[String]) -> String {
    let rel = format!("{}.mofo", module_path.join("/"));
    let joined = match importer_path {
        Some(base) => match Path::new(base).parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(&rel),
            _ => PathBuf::from(&rel),
        },
        None => PathBuf::from(&rel),
    };
    normalize_path(&joined)
}

fn normalize_path_str(raw: &str) -> String {
    normalize_path(Path::new(raw))
}

fn normalize_path(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    let is_abs = path.is_absolute();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(last) = parts.last() {
                    if last != ".." {
                        parts.pop();
                        continue;
                    }
                }
                if !is_abs {
                    parts.push("..".to_string());
                }
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::RootDir | Component::Prefix(_) => {}
        }
    }
    if is_abs {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}
