use std::collections::{HashMap, HashSet};

use crate::compiler::domain::entities::ast::{
    ASTNode, BinaryOp, BuiltinFn, CompareOp, EnumVariantDef, Expression, FunctionContracts,
    MatchArm, MatchPattern, Parameter, Program, Spanned, StructMethod, UnaryOp,
};
use crate::compiler::domain::entities::token::Span;
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::shared::enums::DataType;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExprType {
    Exact(DataType),
    ResultOk(DataType),
    ResultErr(DataType),
    Dynamic,
}

impl ExprType {
    fn matches_expected(&self, expected: &DataType) -> bool {
        if matches!(self, Self::Exact(actual) if actual == expected) {
            return true;
        }
        if let DataType::Option(inner) = expected {
            return matches!(self, Self::Exact(DataType::None)) || self.matches_expected(inner);
        }
        match self {
            Self::Dynamic => true,
            Self::ResultOk(val_dt) => {
                matches!(expected, DataType::Result(ok_dt, _) if val_dt == ok_dt.as_ref())
            }
            Self::ResultErr(err_dt) => {
                matches!(expected, DataType::Result(_, exp_err) if err_dt == exp_err.as_ref())
            }
            Self::Exact(actual) => actual == expected,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Exact(dt) => dt.to_string(),
            Self::ResultOk(dt) => format!("Ok[{}]", dt),
            Self::ResultErr(dt) => format!("Err[{}]", dt),
            Self::Dynamic => "dynamic".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultState {
    ProvenOk,
    ProvenErr,
}

impl ResultState {
    fn negated(self) -> Self {
        match self {
            Self::ProvenOk => Self::ProvenErr,
            Self::ProvenErr => Self::ProvenOk,
        }
    }
}

#[derive(Debug, Clone)]
struct FunctionSig {
    params: Vec<(String, DataType)>,
    return_type: Option<DataType>,
}

#[derive(Debug, Clone)]
struct StructSig {
    fields: Vec<(String, DataType)>,
    methods: HashMap<String, FunctionSig>,
}

#[derive(Debug, Clone)]
struct EnumSig {
    variant_order: Vec<String>,
    variants: HashMap<String, Vec<DataType>>,
}

/// Persistent type-checking environment for interactive REPL sessions.
#[derive(Debug, Clone)]
pub struct ReplTypeEnv {
    env: TypeEnv,
}

impl Default for ReplTypeEnv {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplTypeEnv {
    pub fn new() -> Self {
        Self {
            env: TypeEnv::new(),
        }
    }

    /// Type-checks a REPL chunk against an isolated snapshot of the current environment.
    ///
    /// Allows redefining `struct`, `enum`, and `def` across separate REPL chunks while still
    /// rejecting duplicate type definitions within the same chunk. Returns the updated
    /// environment only when type checking succeeds so callers can commit atomically after execution.
    pub fn check_chunk(&self, program: &Program) -> Result<Self, CompileError> {
        let mut candidate = self.env.clone();
        candidate.result_states.clear();
        candidate.register_top_level_decls(program, true)?;
        candidate.check_block(&program.statements)?;
        Ok(Self { env: candidate })
    }
}

/// Static semantic & type checker running on the parsed AST before execution.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypeCheckerService;

impl TypeCheckerService {
    pub fn new() -> Self {
        Self
    }

    /// Validates all variable types, operators, function calls, and return paths.
    pub fn check_program(&self, program: &Program) -> Result<(), CompileError> {
        let mut checker = TypeEnv::new();
        checker.register_top_level_decls(program, false)?;
        checker.check_block(&program.statements)
    }
}

#[derive(Debug, Clone)]
struct TypeEnv {
    globals: HashMap<String, DataType>,
    locals: Option<HashMap<String, DataType>>,
    result_states: HashMap<String, ResultState>,
    functions: HashMap<String, FunctionSig>,
    structs: HashMap<String, StructSig>,
    struct_names: HashSet<String>,
    enums: HashMap<String, EnumSig>,
    enum_names: HashSet<String>,
    current_fn_name: Option<String>,
    current_return_type: Option<Option<DataType>>,
}

impl TypeEnv {
    fn new() -> Self {
        Self {
            globals: HashMap::new(),
            locals: None,
            result_states: HashMap::new(),
            functions: HashMap::new(),
            structs: HashMap::new(),
            struct_names: HashSet::new(),
            enums: HashMap::new(),
            enum_names: HashSet::new(),
            current_fn_name: None,
            current_return_type: None,
        }
    }

    fn register_top_level_decls(
        &mut self,
        program: &Program,
        allow_redefine: bool,
    ) -> Result<(), CompileError> {
        let mut seen_types = HashSet::new();
        for stmt in &program.statements {
            match &stmt.node {
                ASTNode::StructDef { name, .. } => {
                    if !seen_types.insert(name.clone()) {
                        return Err(CompileError::type_error(
                            format!("Duplicate type definition '{}'.", name),
                            stmt.span,
                        ));
                    }
                    if allow_redefine {
                        self.enum_names.remove(name);
                        self.enums.remove(name);
                        self.structs.remove(name);
                        self.struct_names.insert(name.clone());
                    } else if self.enum_names.contains(name)
                        || !self.struct_names.insert(name.clone())
                    {
                        return Err(CompileError::type_error(
                            format!("Duplicate type definition '{}'.", name),
                            stmt.span,
                        ));
                    }
                }
                ASTNode::EnumDef { name, .. } => {
                    if !seen_types.insert(name.clone()) {
                        return Err(CompileError::type_error(
                            format!("Duplicate type definition '{}'.", name),
                            stmt.span,
                        ));
                    }
                    if allow_redefine {
                        self.struct_names.remove(name);
                        self.structs.remove(name);
                        self.enums.remove(name);
                        self.enum_names.insert(name.clone());
                    } else if self.struct_names.contains(name)
                        || !self.enum_names.insert(name.clone())
                    {
                        return Err(CompileError::type_error(
                            format!("Duplicate type definition '{}'.", name),
                            stmt.span,
                        ));
                    }
                }
                _ => {}
            }
        }

        for stmt in &program.statements {
            match &stmt.node {
                ASTNode::StructDef {
                    name,
                    fields,
                    methods,
                    ..
                } => {
                    let sig = self.build_struct_signature(name, fields, methods, stmt.span)?;
                    self.structs.insert(name.clone(), sig);
                }
                ASTNode::EnumDef { name, variants } => {
                    let sig = self.build_enum_signature(name, variants, stmt.span)?;
                    self.enums.insert(name.clone(), sig);
                }
                _ => {}
            }
        }

        // Pre-register top-level function signatures so forward/mutual calls typecheck.
        for stmt in &program.statements {
            if let ASTNode::FunctionDef {
                name,
                params,
                return_type,
                ..
            } = &stmt.node
            {
                let sig = self.build_signature(params, return_type.as_deref(), stmt.span)?;
                self.functions.insert(name.clone(), sig);
            }
        }

        Ok(())
    }

    fn parse_type(&self, raw: &str, span: Option<Span>) -> Result<DataType, CompileError> {
        DataType::from_str_with_user_types(raw, &self.struct_names, &self.enum_names)
            .map_err(|msg| CompileError::type_error(msg, span))
    }

    fn build_enum_signature(
        &self,
        enum_name: &str,
        variants: &[EnumVariantDef],
        span: Option<Span>,
    ) -> Result<EnumSig, CompileError> {
        let mut variant_order = Vec::with_capacity(variants.len());
        let mut parsed_variants = HashMap::new();
        for variant in variants {
            if parsed_variants.contains_key(&variant.name) {
                return Err(CompileError::type_error(
                    format!("Duplicate variant '{}' in enum '{}'.", variant.name, enum_name),
                    span,
                ));
            }
            let mut payload = Vec::with_capacity(variant.payload_types.len());
            for pt in &variant.payload_types {
                payload.push(self.parse_type(pt, span)?);
            }
            variant_order.push(variant.name.clone());
            parsed_variants.insert(variant.name.clone(), payload);
        }
        Ok(EnumSig {
            variant_order,
            variants: parsed_variants,
        })
    }

    fn build_struct_signature(
        &self,
        struct_name: &str,
        fields: &[Parameter],
        methods: &[StructMethod],
        span: Option<Span>,
    ) -> Result<StructSig, CompileError> {
        let mut parsed_fields = Vec::with_capacity(fields.len());
        let mut seen = HashSet::new();
        for field in fields {
            if !seen.insert(field.name.clone()) {
                return Err(CompileError::type_error(
                    format!("Duplicate field '{}' in struct '{}'.", field.name, struct_name),
                    span,
                ));
            }
            let dt = self.parse_type(&field.var_type, span)?;
            parsed_fields.push((field.name.clone(), dt));
        }

        let mut parsed_methods = HashMap::new();
        for method in methods {
            if seen.contains(&method.name) {
                return Err(CompileError::type_error(
                    format!(
                        "Method '{}' in struct '{}' conflicts with a field of the same name.",
                        method.name, struct_name
                    ),
                    span,
                ));
            }
            if parsed_methods.contains_key(&method.name) {
                return Err(CompileError::type_error(
                    format!(
                        "Duplicate method '{}' in struct '{}'.",
                        method.name, struct_name
                    ),
                    span,
                ));
            }
            let sig =
                self.build_signature(&method.params, method.return_type.as_deref(), span)?;
            parsed_methods.insert(method.name.clone(), sig);
        }

        Ok(StructSig {
            fields: parsed_fields,
            methods: parsed_methods,
        })
    }

    fn build_signature(
        &self,
        params: &[Parameter],
        return_type: Option<&str>,
        span: Option<Span>,
    ) -> Result<FunctionSig, CompileError> {
        let mut parsed_params = Vec::with_capacity(params.len());
        for param in params {
            let dt = self.parse_type(&param.var_type, span)?;
            parsed_params.push((param.name.clone(), dt));
        }

        let parsed_return = match return_type {
            Some(rt) => Some(self.parse_type(rt, span)?),
            None => None,
        };

        Ok(FunctionSig {
            params: parsed_params,
            return_type: parsed_return,
        })
    }

    fn lookup_var(&self, name: &str) -> Option<DataType> {
        self.locals
            .as_ref()
            .and_then(|locs| locs.get(name).cloned())
            .or_else(|| self.globals.get(name).cloned())
    }

    fn declare_var(&mut self, name: String, dt: DataType) {
        self.result_states.remove(&name);
        if let Some(locs) = &mut self.locals {
            locs.insert(name, dt);
        } else {
            self.globals.insert(name, dt);
        }
    }

    fn narrow_var_to_inner(&mut self, var_name: &str) {
        if let Some(locs) = &mut self.locals {
            if let Some(DataType::Option(inner)) = locs.get(var_name).cloned() {
                locs.insert(var_name.to_string(), *inner);
                return;
            }
        }
        if let Some(DataType::Option(inner)) = self.globals.get(var_name).cloned() {
            self.globals.insert(var_name.to_string(), *inner);
        }
    }

    fn snapshot_scope(
        &self,
    ) -> (
        HashMap<String, DataType>,
        Option<HashMap<String, DataType>>,
        HashMap<String, ResultState>,
    ) {
        (
            self.globals.clone(),
            self.locals.clone(),
            self.result_states.clone(),
        )
    }

    fn restore_scope(
        &mut self,
        snapshot: (
            HashMap<String, DataType>,
            Option<HashMap<String, DataType>>,
            HashMap<String, ResultState>,
        ),
    ) {
        self.globals = snapshot.0;
        self.locals = snapshot.1;
        self.result_states = snapshot.2;
    }

    fn check_block(&mut self, statements: &[Spanned<ASTNode>]) -> Result<(), CompileError> {
        for stmt in statements {
            self.check_statement(stmt)?;
        }
        Ok(())
    }

    fn check_statement(&mut self, stmt: &Spanned<ASTNode>) -> Result<(), CompileError> {
        match &stmt.node {
            ASTNode::PrintStatement(expr) => {
                self.require_value(expr, None)?;
                Ok(())
            }
            ASTNode::Assert { condition, message } => {
                let cond_type = self.require_value(condition, Some(&DataType::Bool))?;
                if !cond_type.matches_expected(&DataType::Bool) {
                    return Err(CompileError::type_error(
                        format!(
                            "assertf() condition must be 'bool', got '{}'.",
                            cond_type.label()
                        ),
                        condition.span.or(stmt.span),
                    ));
                }
                if let Some(msg_expr) = message {
                    self.require_value(msg_expr, None)?;
                }
                Ok(())
            }
            ASTNode::ExpressionStatement(expr) => {
                self.check_expr(expr, None)?;
                Ok(())
            }
            ASTNode::Assignment {
                name,
                var_type,
                value,
            } => {
                let expected = self.parse_type(var_type, stmt.span)?;
                let actual = self.require_value(value, Some(&expected))?;
                if !actual.matches_expected(&expected) {
                    return Err(CompileError::type_error(
                        format!(
                            "Type mismatch for variable '{}': expected '{}', got '{}'.",
                            name,
                            expected,
                            actual.label()
                        ),
                        value.span.or(stmt.span),
                    ));
                }
                self.declare_var(name.clone(), expected);
                Ok(())
            }
            ASTNode::Reassignment { name, op, value } => {
                let existing = self.lookup_var(name).ok_or_else(|| {
                    CompileError::type_error(format!("Undefined variable '{}'.", name), stmt.span)
                })?;

                let expected_rhs = if op.is_none() { Some(&existing) } else { None };
                let rhs = self.require_value(value, expected_rhs)?;
                let resulting = match op {
                    None => rhs,
                    Some(bin_op) => check_binary_types(
                        *bin_op,
                        ExprType::Exact(existing.clone()),
                        rhs,
                        value,
                        stmt.span,
                    )?,
                };

                if !resulting.matches_expected(&existing) {
                    return Err(CompileError::type_error(
                        format!(
                            "Type mismatch for variable '{}': expected '{}', got '{}'.",
                            name,
                            existing,
                            resulting.label()
                        ),
                        value.span.or(stmt.span),
                    ));
                }
                self.result_states.remove(name);
                Ok(())
            }
            ASTNode::IndexReassignment {
                target,
                index,
                op,
                value,
            } => {
                let target_type = self.require_value(target, None)?;
                let (key_type, val_type, is_dict) = match target_type {
                    ExprType::Exact(DataType::List(inner)) => (DataType::Int, *inner, false),
                    ExprType::Exact(DataType::Dict(k, v)) => (*k, *v, true),
                    ExprType::Exact(other) => {
                        return Err(CompileError::type_error(
                            format!("'{}' object does not support item assignment.", other),
                            target.span.or(stmt.span),
                        ));
                    }
                    ExprType::Dynamic => {
                        self.require_value(index, None)?;
                        self.require_value(value, None)?;
                        return Ok(());
                    }
                    other @ (ExprType::ResultOk(_) | ExprType::ResultErr(_)) => {
                        return Err(CompileError::type_error(
                            format!("'{}' object does not support item assignment.", other.label()),
                            target.span.or(stmt.span),
                        ));
                    }
                };

                let idx_type = self.require_value(index, Some(&key_type))?;
                if !idx_type.matches_expected(&key_type) {
                    let msg = if is_dict {
                        format!(
                            "Dict key must be '{}', got '{}'.",
                            key_type,
                            idx_type.label()
                        )
                    } else {
                        format!("List index must be 'int', got '{}'.", idx_type.label())
                    };
                    return Err(CompileError::type_error(msg, index.span.or(stmt.span)));
                }

                let expected_rhs = if op.is_none() { Some(&val_type) } else { None };
                let rhs = self.require_value(value, expected_rhs)?;
                let resulting = match op {
                    None => rhs,
                    Some(bin_op) => check_binary_types(
                        *bin_op,
                        ExprType::Exact(val_type.clone()),
                        rhs,
                        value,
                        stmt.span,
                    )?,
                };

                if !resulting.matches_expected(&val_type) {
                    let msg = if is_dict {
                        format!(
                            "Type mismatch in dict assignment: expected '{}', got '{}'.",
                            val_type,
                            resulting.label()
                        )
                    } else {
                        format!(
                            "Type mismatch in list element assignment: expected '{}', got '{}'.",
                            val_type,
                            resulting.label()
                        )
                    };
                    return Err(CompileError::type_error(msg, value.span.or(stmt.span)));
                }
                Ok(())
            }
            ASTNode::FieldReassignment {
                target,
                field,
                op,
                value,
            } => {
                let target_type = self.require_value(target, None)?;
                let field_type = match target_type {
                    ExprType::Exact(DataType::Struct(s_name)) => {
                        let sig = self.structs.get(&s_name).ok_or_else(|| {
                            CompileError::type_error(
                                format!("Unknown struct '{}'.", s_name),
                                target.span.or(stmt.span),
                            )
                        })?;
                        sig.fields
                            .iter()
                            .find(|(f_name, _)| f_name == field)
                            .map(|(_, dt)| dt.clone())
                            .ok_or_else(|| {
                                CompileError::type_error(
                                    format!("Struct '{}' has no field '{}'.", s_name, field),
                                    target.span.or(stmt.span),
                                )
                            })?
                    }
                    ExprType::Dynamic => {
                        self.require_value(value, None)?;
                        return Ok(());
                    }
                    other => {
                        return Err(CompileError::type_error(
                            format!(
                                "'{}' object does not support field assignment.",
                                other.label()
                            ),
                            target.span.or(stmt.span),
                        ));
                    }
                };

                let expected_rhs = if op.is_none() { Some(&field_type) } else { None };
                let rhs = self.require_value(value, expected_rhs)?;
                let resulting = match op {
                    None => rhs,
                    Some(bin_op) => check_binary_types(
                        *bin_op,
                        ExprType::Exact(field_type.clone()),
                        rhs,
                        value,
                        stmt.span,
                    )?,
                };
                if !resulting.matches_expected(&field_type) {
                    return Err(CompileError::type_error(
                        format!(
                            "Type mismatch for field '{}': expected '{}', got '{}'.",
                            field,
                            field_type,
                            resulting.label()
                        ),
                        value.span.or(stmt.span),
                    ));
                }
                Ok(())
            }
            ASTNode::StructDef {
                name,
                fields,
                invariants,
                methods,
            } => {
                if self.locals.is_some() {
                    return Err(CompileError::type_error(
                        "struct definitions are only allowed at module top level.",
                        stmt.span,
                    ));
                }
                let sig = if let Some(existing) = self.structs.get(name).cloned() {
                    existing
                } else {
                    self.struct_names.insert(name.clone());
                    let built =
                        self.build_struct_signature(name, fields, methods, stmt.span)?;
                    self.structs.insert(name.clone(), built.clone());
                    built
                };

                if !invariants.is_empty() {
                    let prev_locals = self.locals.take();
                    let mut field_locals = HashMap::new();
                    for (f_name, f_dt) in &sig.fields {
                        field_locals.insert(f_name.clone(), f_dt.clone());
                    }
                    self.locals = Some(field_locals);

                    let inv_res = (|| -> Result<(), CompileError> {
                        for inv in invariants {
                            let t = self.require_value(inv, Some(&DataType::Bool))?;
                            if !t.matches_expected(&DataType::Bool) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "struct invariant must be 'bool', got '{}'.",
                                        t.label()
                                    ),
                                    inv.span.or(stmt.span),
                                ));
                            }
                            if matches!(eval_const_expr(inv), Some(v) if !v.is_truthy()) {
                                return Err(CompileError::type_error(
                                    "struct invariant is statically False.",
                                    inv.span.or(stmt.span),
                                ));
                            }
                        }
                        Ok(())
                    })();

                    self.locals = prev_locals;
                    inv_res?;
                }

                for method in methods {
                    let m_sig = sig
                        .methods
                        .get(&method.name)
                        .cloned()
                        .expect("struct method registered above");
                    let mut m_locals = HashMap::new();
                    m_locals.insert("self".to_string(), DataType::Struct(name.clone()));
                    for (p_name, p_dt) in &m_sig.params {
                        m_locals.insert(p_name.clone(), p_dt.clone());
                    }
                    let mut param_names = vec!["self".to_string()];
                    param_names.extend(m_sig.params.iter().map(|(p, _)| p.clone()));
                    let display_name = format!("{}.{}", name, method.name);
                    self.check_callable_body(
                        &display_name,
                        m_locals,
                        &param_names,
                        &m_sig.return_type,
                        &method.contracts,
                        &method.body,
                        stmt.span,
                    )?;
                }
                Ok(())
            }
            ASTNode::EnumDef { name, variants } => {
                if self.locals.is_some() {
                    return Err(CompileError::type_error(
                        "enum definitions are only allowed at module top level.",
                        stmt.span,
                    ));
                }
                if !self.enums.contains_key(name) {
                    self.enum_names.insert(name.clone());
                    let sig = self.build_enum_signature(name, variants, stmt.span)?;
                    self.enums.insert(name.clone(), sig);
                }
                Ok(())
            }
            ASTNode::Match { subject, arms } => self.check_match(subject, arms, stmt.span),
            ASTNode::If {
                branches,
                else_body,
            } => {
                let mut cumulative_else_narrowings: Vec<String> = Vec::new();
                let mut post_if_narrowings: Vec<String> = Vec::new();
                let mut cumulative_else_results: Vec<(String, ResultState)> = Vec::new();
                let mut post_if_results: Vec<(String, ResultState)> = Vec::new();

                for (idx, (cond, body)) in branches.iter().enumerate() {
                    self.require_value(cond, None)?;
                    let snap = self.snapshot_scope();
                    for v in &cumulative_else_narrowings {
                        self.narrow_var_to_inner(v);
                    }
                    for (v, state) in &cumulative_else_results {
                        self.result_states.insert(v.clone(), *state);
                    }
                    let mut branch_narrowings = Vec::new();
                    collect_not_none_vars(cond, &mut branch_narrowings);
                    for v in &branch_narrowings {
                        self.narrow_var_to_inner(v);
                    }
                    let mut branch_results = Vec::new();
                    collect_result_checks(cond, &mut branch_results);
                    for (v, state) in branch_results {
                        self.result_states.insert(v, state);
                    }
                    let res = self.check_block(body);
                    self.restore_scope(snap);
                    res?;

                    if let Some(is_none_var) = extract_is_none_var(cond) {
                        cumulative_else_narrowings.push(is_none_var.clone());
                        if idx == 0
                            && branches.len() == 1
                            && else_body.is_none()
                            && block_definitely_exits(body)
                        {
                            post_if_narrowings.push(is_none_var);
                        }
                    }
                    if let Some((res_var, state)) = extract_single_result_check(cond) {
                        let negated = state.negated();
                        cumulative_else_results.push((res_var.clone(), negated));
                        if idx == 0
                            && branches.len() == 1
                            && else_body.is_none()
                            && block_definitely_exits(body)
                        {
                            post_if_results.push((res_var, negated));
                        }
                    }
                }
                if let Some(body) = else_body {
                    let snap = self.snapshot_scope();
                    for v in &cumulative_else_narrowings {
                        self.narrow_var_to_inner(v);
                    }
                    for (v, state) in &cumulative_else_results {
                        self.result_states.insert(v.clone(), *state);
                    }
                    let res = self.check_block(body);
                    self.restore_scope(snap);
                    res?;
                }
                for v in post_if_narrowings {
                    self.narrow_var_to_inner(&v);
                }
                for (v, state) in post_if_results {
                    self.result_states.insert(v, state);
                }
                Ok(())
            }
            ASTNode::While { condition, body } => {
                self.require_value(condition, None)?;
                let snap = self.snapshot_scope();
                let res = self.check_block(body);
                self.restore_scope(snap);
                res
            }
            ASTNode::ForRange {
                var_name,
                args,
                body,
            } => {
                for arg in args {
                    let arg_type = self.require_value(arg, Some(&DataType::Int))?;
                    if !arg_type.matches_expected(&DataType::Int) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for rangef(): expected 'int', got '{}'.",
                                arg_type.label()
                            ),
                            arg.span.or(stmt.span),
                        ));
                    }
                }
                if args.len() == 3 && matches!(eval_const_expr(&args[2]), Some(ConstVal::Int(0))) {
                    return Err(CompileError::type_error(
                        "rangef() arg 3 must not be zero.",
                        args[2].span.or(stmt.span),
                    ));
                }

                self.check_loop_with_var(var_name, DataType::Int, body, stmt.span)
            }
            ASTNode::ForEach {
                var_name,
                iterable,
                body,
            } => {
                let iter_type = self.require_value(iterable, None)?;
                let elem_type = match iter_type {
                    ExprType::Exact(DataType::List(inner)) => *inner,
                    ExprType::Exact(DataType::Dict(key, _)) => *key,
                    ExprType::Exact(DataType::Str) => DataType::Str,
                    other => {
                        return Err(CompileError::type_error(
                            format!("Cannot iterate over type '{}'.", other.label()),
                            iterable.span.or(stmt.span),
                        ));
                    }
                };
                self.check_loop_with_var(var_name, elem_type, body, stmt.span)
            }
            ASTNode::FunctionDef {
                name,
                params,
                return_type,
                contracts,
                body,
            } => {
                let sig = self.build_signature(params, return_type.as_deref(), stmt.span)?;
                self.functions.insert(name.clone(), sig.clone());

                let mut fn_locals = HashMap::new();
                for (p_name, p_type) in &sig.params {
                    fn_locals.insert(p_name.clone(), p_type.clone());
                }
                let param_names: Vec<String> =
                    sig.params.iter().map(|(p, _)| p.clone()).collect();
                self.check_callable_body(
                    name,
                    fn_locals,
                    &param_names,
                    &sig.return_type,
                    contracts,
                    body,
                    stmt.span,
                )
            }
            ASTNode::Return(expr) => {
                let fn_name = self
                    .current_fn_name
                    .clone()
                    .unwrap_or_else(|| "<function>".to_string());
                let ret_sig = self.current_return_type.clone();
                match (ret_sig, expr) {
                    (Some(Some(expected)), Some(val_expr)) => {
                        let actual = self.require_value(val_expr, Some(&expected))?;
                        if !actual.matches_expected(&expected) {
                            return Err(CompileError::type_error(
                                format!(
                                    "Return type mismatch in {}(): expected '{}', got '{}'.",
                                    fn_name,
                                    expected,
                                    actual.label()
                                ),
                                val_expr.span.or(stmt.span),
                            ));
                        }
                        Ok(())
                    }
                    (Some(Some(expected)), None) => Err(CompileError::type_error(
                        format!(
                            "{}() must return a value of type '{}'.",
                            fn_name, expected
                        ),
                        stmt.span,
                    )),
                    (Some(None), Some(val_expr)) => {
                        self.require_value(val_expr, None)?;
                        Err(CompileError::type_error(
                            format!(
                                "{}() does not declare a return type and cannot return a value.",
                                fn_name
                            ),
                            stmt.span,
                        ))
                    }
                    (Some(None), None) => Ok(()),
                    (None, _) => Err(CompileError::type_error(
                        "'return' outside function.",
                        stmt.span,
                    )),
                }
            }
            ASTNode::Import { .. } => Err(CompileError::type_error(
                "import statements are only allowed at module top level.",
                stmt.span,
            )),
            ASTNode::Break | ASTNode::Continue | ASTNode::Pass => Ok(()),
        }
    }

    fn check_match(
        &mut self,
        subject: &Spanned<Expression>,
        arms: &[MatchArm],
        span: Option<Span>,
    ) -> Result<(), CompileError> {
        let subject_type = self.require_value(subject, None)?;
        let mut has_wildcard = false;

        match subject_type {
            ExprType::Exact(DataType::Enum(ref enum_name)) => {
                let enum_sig = self.enums.get(enum_name).cloned().ok_or_else(|| {
                    CompileError::type_error(format!("Unknown enum '{}'.", enum_name), span)
                })?;
                let mut covered = HashSet::new();

                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match &arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::EnumVariant {
                            enum_name: pat_enum,
                            variant,
                            bindings,
                        } => {
                            if pat_enum != enum_name {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Pattern '{}.{}' does not match subject type '{}'.",
                                        pat_enum, variant, enum_name
                                    ),
                                    arm_span,
                                ));
                            }
                            let Some(payload_dts) = enum_sig.variants.get(variant) else {
                                return Err(CompileError::type_error(
                                    format!("Enum '{}' has no variant '{}'.", enum_name, variant),
                                    arm_span,
                                ));
                            };
                            if bindings.len() != payload_dts.len() {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Pattern '{}.{}' expected {} binding(s), got {}.",
                                        enum_name,
                                        variant,
                                        payload_dts.len(),
                                        bindings.len()
                                    ),
                                    arm_span,
                                ));
                            }
                            if !covered.insert(variant.clone()) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Duplicate match arm for '{}.{}'.",
                                        enum_name, variant
                                    ),
                                    arm_span,
                                ));
                            }
                            let arm_bindings = collect_unique_bindings(
                                bindings.iter().zip(payload_dts.iter()),
                                arm_span,
                            )?;
                            self.check_match_arm_body(&arm.body, arm_bindings)?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid match pattern for enum '{}' (expected '{}.Variant' or '_').",
                                    enum_name, enum_name
                                ),
                                arm_span,
                            ));
                        }
                    }
                }

                if !has_wildcard {
                    let missing: Vec<&str> = enum_sig
                        .variant_order
                        .iter()
                        .filter(|v| !covered.contains(*v))
                        .map(String::as_str)
                        .collect();
                    if !missing.is_empty() {
                        return Err(CompileError::type_error(
                            format!(
                                "Non-exhaustive match on enum '{}': missing variant(s) {}.",
                                enum_name,
                                missing.join(", ")
                            ),
                            span,
                        ));
                    }
                }
            }
            ExprType::Exact(DataType::Option(ref inner)) => {
                let mut covered_none = false;
                let mut covered_some = false;

                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match &arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::None => {
                            if covered_none {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'None'.",
                                    arm_span,
                                ));
                            }
                            covered_none = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::Some { binding } => {
                            if covered_some {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'Some(...)'.",
                                    arm_span,
                                ));
                            }
                            covered_some = true;
                            let mut bindings = Vec::new();
                            if binding != "_" {
                                bindings.push((binding.clone(), (**inner).clone()));
                            }
                            self.check_match_arm_body(&arm.body, bindings)?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid match pattern for 'Option[{}]' (expected 'Some(x)', 'None', or '_').",
                                    inner
                                ),
                                arm_span,
                            ));
                        }
                    }
                }

                if !has_wildcard {
                    let mut missing = Vec::new();
                    if !covered_none {
                        missing.push("None");
                    }
                    if !covered_some {
                        missing.push("Some(...)");
                    }
                    if !missing.is_empty() {
                        return Err(CompileError::type_error(
                            format!(
                                "Non-exhaustive match on 'Option[{}]': missing {}.",
                                inner,
                                missing.join(", ")
                            ),
                            span,
                        ));
                    }
                }
            }
            ExprType::Exact(DataType::Result(ref ok_dt, ref err_dt)) => {
                let mut covered_ok = false;
                let mut covered_err = false;

                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match &arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::Ok { binding } => {
                            if covered_ok {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'Ok(...)'.",
                                    arm_span,
                                ));
                            }
                            covered_ok = true;
                            let mut bindings = Vec::new();
                            if binding != "_" {
                                bindings.push((binding.clone(), (**ok_dt).clone()));
                            }
                            self.check_match_arm_body(&arm.body, bindings)?;
                        }
                        MatchPattern::Err { binding } => {
                            if covered_err {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'Err(...)'.",
                                    arm_span,
                                ));
                            }
                            covered_err = true;
                            let mut bindings = Vec::new();
                            if binding != "_" {
                                bindings.push((binding.clone(), (**err_dt).clone()));
                            }
                            self.check_match_arm_body(&arm.body, bindings)?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid match pattern for 'Result[{}, {}]' (expected 'Ok(x)', 'Err(e)', or '_').",
                                    ok_dt, err_dt
                                ),
                                arm_span,
                            ));
                        }
                    }
                }

                if !has_wildcard {
                    let mut missing = Vec::new();
                    if !covered_ok {
                        missing.push("Ok(...)");
                    }
                    if !covered_err {
                        missing.push("Err(...)");
                    }
                    if !missing.is_empty() {
                        return Err(CompileError::type_error(
                            format!(
                                "Non-exhaustive match on 'Result[{}, {}]': missing {}.",
                                ok_dt,
                                err_dt,
                                missing.join(", ")
                            ),
                            span,
                        ));
                    }
                }
            }
            ExprType::Exact(DataType::Bool) => {
                let mut covered_true = false;
                let mut covered_false = false;
                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::BoolLiteral(true) => {
                            if covered_true {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'True'.",
                                    arm_span,
                                ));
                            }
                            covered_true = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::BoolLiteral(false) => {
                            if covered_false {
                                return Err(CompileError::type_error(
                                    "Duplicate match arm for 'False'.",
                                    arm_span,
                                ));
                            }
                            covered_false = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                "Invalid match pattern for 'bool' (expected 'True', 'False', or '_').",
                                arm_span,
                            ));
                        }
                    }
                }
                if !has_wildcard && (!covered_true || !covered_false) {
                    return Err(CompileError::type_error(
                        "Non-exhaustive match on 'bool': missing True/False (or 'case _:').",
                        span,
                    ));
                }
            }
            ExprType::Exact(DataType::Int) => {
                let mut seen_ints = HashSet::new();
                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::IntLiteral(n) => {
                            if !seen_ints.insert(n) {
                                return Err(CompileError::type_error(
                                    format!("Duplicate match arm for '{}'.", n),
                                    arm_span,
                                ));
                            }
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                "Invalid match pattern for 'int' (expected integer literal or '_').",
                                arm_span,
                            ));
                        }
                    }
                }
                if !has_wildcard {
                    return Err(CompileError::type_error(
                        "Non-exhaustive match on 'int': add a wildcard 'case _:' arm.",
                        span,
                    ));
                }
            }
            ExprType::Exact(DataType::Str) => {
                let mut seen_strs = HashSet::new();
                for arm in arms {
                    let arm_span = arm.span.or(span);
                    if has_wildcard {
                        return Err(CompileError::type_error(
                            "Unreachable match arm after wildcard 'case _:'.",
                            arm_span,
                        ));
                    }
                    match &arm.pattern {
                        MatchPattern::Wildcard => {
                            has_wildcard = true;
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        MatchPattern::StrLiteral(s) => {
                            if !seen_strs.insert(s.clone()) {
                                return Err(CompileError::type_error(
                                    format!("Duplicate match arm for \"{}\".", s),
                                    arm_span,
                                ));
                            }
                            self.check_match_arm_body(&arm.body, Vec::new())?;
                        }
                        _ => {
                            return Err(CompileError::type_error(
                                "Invalid match pattern for 'str' (expected string literal or '_').",
                                arm_span,
                            ));
                        }
                    }
                }
                if !has_wildcard {
                    return Err(CompileError::type_error(
                        "Non-exhaustive match on 'str': add a wildcard 'case _:' arm.",
                        span,
                    ));
                }
            }
            ExprType::Dynamic => {
                for arm in arms {
                    self.check_match_arm_body(&arm.body, Vec::new())?;
                }
            }
            other => {
                return Err(CompileError::type_error(
                    format!(
                        "Match subject type '{}' does not support pattern matching; expected enum, Option, Result, bool, int, or str.",
                        other.label()
                    ),
                    subject.span.or(span),
                ));
            }
        }

        Ok(())
    }

    fn check_match_arm_body(
        &mut self,
        body: &[Spanned<ASTNode>],
        bindings: Vec<(String, DataType)>,
    ) -> Result<(), CompileError> {
        let snap = self.snapshot_scope();
        for (name, dt) in bindings {
            self.declare_var(name, dt);
        }
        let res = self.check_block(body);
        self.restore_scope(snap);
        res
    }

    #[allow(clippy::too_many_arguments)]
    fn check_callable_body(
        &mut self,
        display_name: &str,
        locals: HashMap<String, DataType>,
        param_names: &[String],
        return_type: &Option<DataType>,
        contracts: &FunctionContracts,
        body: &[Spanned<ASTNode>],
        span: Option<Span>,
    ) -> Result<(), CompileError> {
        let prev_locals = self.locals.take();
        let prev_result_states = std::mem::take(&mut self.result_states);
        let prev_fn_name = self.current_fn_name.replace(display_name.to_string());
        let prev_ret = self.current_return_type.replace(return_type.clone());

        self.locals = Some(locals);

        let contract_res = (|| -> Result<(), CompileError> {
            for req in &contracts.requires {
                let t = self.require_value(req, Some(&DataType::Bool))?;
                if !t.matches_expected(&DataType::Bool) {
                    return Err(CompileError::type_error(
                        format!("requires condition must be 'bool', got '{}'.", t.label()),
                        req.span.or(span),
                    ));
                }
                if matches!(eval_const_expr(req), Some(v) if !v.is_truthy()) {
                    return Err(CompileError::type_error(
                        "requires condition is statically False (function can never be called).",
                        req.span.or(span),
                    ));
                }
            }

            if let Some(ret_dt) = return_type {
                if let Some(locs) = &mut self.locals {
                    locs.entry("result".to_string())
                        .or_insert_with(|| ret_dt.clone());
                }
            }
            for ens in &contracts.ensures {
                let t = self.require_value(ens, Some(&DataType::Bool))?;
                if !t.matches_expected(&DataType::Bool) {
                    return Err(CompileError::type_error(
                        format!("ensures condition must be 'bool', got '{}'.", t.label()),
                        ens.span.or(span),
                    ));
                }
                if matches!(eval_const_expr(ens), Some(v) if !v.is_truthy()) {
                    return Err(CompileError::type_error(
                        "ensures condition is statically False (postcondition can never hold).",
                        ens.span.or(span),
                    ));
                }
            }
            if let Some(locs) = &mut self.locals {
                if !param_names.iter().any(|p| p == "result") {
                    locs.remove("result");
                }
            }
            Ok(())
        })();

        let body_res = if contract_res.is_ok() {
            let mut req_narrowings = Vec::new();
            let mut req_results = Vec::new();
            for req in &contracts.requires {
                collect_not_none_vars(req, &mut req_narrowings);
                collect_result_checks(req, &mut req_results);
            }
            for v in req_narrowings {
                self.narrow_var_to_inner(&v);
            }
            for (v, state) in req_results {
                self.result_states.insert(v, state);
            }
            self.check_block(body)
        } else {
            Ok(())
        };

        self.locals = prev_locals;
        self.result_states = prev_result_states;
        self.current_fn_name = prev_fn_name;
        self.current_return_type = prev_ret;

        contract_res?;
        body_res?;

        if let Some(expected_ret) = return_type {
            if !block_definitely_returns(body) {
                return Err(CompileError::type_error(
                    format!(
                        "{}() may exit without returning a value of type '{}'.",
                        display_name, expected_ret
                    ),
                    span,
                ));
            }
        }

        Ok(())
    }

    fn check_loop_with_var(
        &mut self,
        var_name: &str,
        elem_type: DataType,
        body: &[Spanned<ASTNode>],
        span: Option<Span>,
    ) -> Result<(), CompileError> {
        if let Some(existing) = self.lookup_var(var_name) {
            if existing != elem_type {
                return Err(CompileError::type_error(
                    format!(
                        "Type mismatch for variable '{}': expected '{}', got '{}'.",
                        var_name, existing, elem_type
                    ),
                    span,
                ));
            }
        }

        let snap = self.snapshot_scope();
        self.declare_var(var_name.to_string(), elem_type);
        let res = self.check_block(body);
        self.restore_scope(snap);
        res
    }

    fn require_value(
        &mut self,
        expr: &Spanned<Expression>,
        expected: Option<&DataType>,
    ) -> Result<ExprType, CompileError> {
        match self.check_expr(expr, expected)? {
            Some(t) => Ok(t),
            None => {
                let fn_name = match &expr.node {
                    Expression::FunctionCall { name, .. } => name.as_str(),
                    Expression::BuiltinCall { func, .. } => func.as_str(),
                    Expression::MethodCall { method, .. } => method.as_str(),
                    _ => "expression",
                };
                Err(CompileError::type_error(
                    format!("Function '{}()' does not return a value.", fn_name),
                    expr.span,
                ))
            }
        }
    }

    fn check_expr(
        &mut self,
        expr: &Spanned<Expression>,
        expected: Option<&DataType>,
    ) -> Result<Option<ExprType>, CompileError> {
        match &expr.node {
            Expression::Variable(name) => {
                let dt = self.lookup_var(name).ok_or_else(|| {
                    CompileError::type_error(format!("Undefined variable '{}'.", name), expr.span)
                })?;
                Ok(Some(ExprType::Exact(dt)))
            }
            Expression::StringLiteral(_) => Ok(Some(ExprType::Exact(DataType::Str))),
            Expression::IntLiteral(_) => Ok(Some(ExprType::Exact(DataType::Int))),
            Expression::FloatLiteral(_) => Ok(Some(ExprType::Exact(DataType::Float))),
            Expression::BoolLiteral(_) => Ok(Some(ExprType::Exact(DataType::Bool))),
            Expression::NoneLiteral => Ok(Some(ExprType::Exact(DataType::None))),
            Expression::ListLiteral(items) => self.check_list_literal(items, expected, expr.span),
            Expression::DictLiteral(entries) => self.check_dict_literal(entries, expected, expr.span),
            Expression::Index { target, index } => {
                let target_type = self.require_value(target, None)?;
                let expected_idx = match &target_type {
                    ExprType::Exact(DataType::Dict(k, _)) => Some(k.as_ref()),
                    ExprType::Exact(_) | ExprType::ResultOk(_) | ExprType::ResultErr(_) => {
                        Some(&DataType::Int)
                    }
                    ExprType::Dynamic => None,
                };
                let idx_type = self.require_value(index, expected_idx)?;

                if let Some(exp_idx) = expected_idx {
                    if !idx_type.matches_expected(exp_idx) {
                        let msg = if matches!(target_type, ExprType::Exact(DataType::Dict(_, _))) {
                            format!("Dict key must be '{}', got '{}'.", exp_idx, idx_type.label())
                        } else {
                            format!("Index must be 'int', got '{}'.", idx_type.label())
                        };
                        return Err(CompileError::type_error(msg, index.span.or(expr.span)));
                    }
                }

                if let Expression::ListLiteral(items) = &target.node {
                    if let Some(ConstVal::Int(idx)) = eval_const_expr(index) {
                        let len = items.len() as i64;
                        if idx < -len || idx >= len {
                            return Err(CompileError::type_error(
                                format!(
                                    "Constant list index {} is out of bounds for length {}.",
                                    idx, len
                                ),
                                index.span.or(expr.span),
                            ));
                        }
                    }
                }
                match target_type {
                    ExprType::Exact(DataType::List(inner)) => Ok(Some(ExprType::Exact(*inner))),
                    ExprType::Exact(DataType::Dict(_, val)) => Ok(Some(ExprType::Exact(*val))),
                    ExprType::Exact(DataType::Str) => Ok(Some(ExprType::Exact(DataType::Str))),
                    ExprType::Dynamic => Ok(Some(ExprType::Dynamic)),
                    other => Err(CompileError::type_error(
                        format!("'{}' object is not subscriptable.", other.label()),
                        target.span.or(expr.span),
                    )),
                }
            }
            Expression::Slice {
                target,
                start,
                end,
                step,
            } => {
                let target_type = self.require_value(target, None)?;
                for bound in [start.as_deref(), end.as_deref(), step.as_deref()]
                    .into_iter()
                    .flatten()
                {
                    let bt = self.require_value(bound, Some(&DataType::Int))?;
                    if !bt.matches_expected(&DataType::Int) {
                        return Err(CompileError::type_error(
                            format!("Slice indices must be 'int', got '{}'.", bt.label()),
                            bound.span.or(expr.span),
                        ));
                    }
                }
                if let Some(step_expr) = step {
                    if matches!(eval_const_expr(step_expr), Some(ConstVal::Int(0))) {
                        return Err(CompileError::type_error(
                            "Slice step cannot be zero.",
                            step_expr.span.or(expr.span),
                        ));
                    }
                }
                match &target_type {
                    ExprType::Exact(DataType::List(_) | DataType::Str) | ExprType::Dynamic => {
                        Ok(Some(target_type))
                    }
                    other => Err(CompileError::type_error(
                        format!("'{}' object is not subscriptable.", other.label()),
                        target.span.or(expr.span),
                    )),
                }
            }
            Expression::Unary { op, operand } => {
                let inner = self.require_value(operand, None)?;
                match op {
                    UnaryOp::Not => Ok(Some(ExprType::Exact(DataType::Bool))),
                    UnaryOp::Plus | UnaryOp::Minus => {
                        let op_sym = if *op == UnaryOp::Plus { "+" } else { "-" };
                        match inner {
                            ExprType::Exact(DataType::Int) => Ok(Some(ExprType::Exact(DataType::Int))),
                            ExprType::Exact(DataType::Float) => {
                                Ok(Some(ExprType::Exact(DataType::Float)))
                            }
                            ExprType::Dynamic => Ok(Some(ExprType::Dynamic)),
                            other => Err(CompileError::type_error(
                                format!(
                                    "Bad operand type for unary '{}': '{}'.",
                                    op_sym,
                                    other.label()
                                ),
                                expr.span,
                            )),
                        }
                    }
                }
            }
            Expression::Binary { op, left, right } => {
                let lhs = self.require_value(left, None)?;
                let rhs = self.require_value(right, None)?;
                check_binary_types(*op, lhs, rhs, right, expr.span).map(Some)
            }
            Expression::Comparison { left, comparisons } => {
                let mut current = self.require_value(left, None)?;
                for (op, rhs_expr) in comparisons {
                    let next = self.require_value(rhs_expr, None)?;
                    check_compare_types(*op, &current, &next, rhs_expr.span.or(expr.span))?;
                    current = next;
                }
                Ok(Some(ExprType::Exact(DataType::Bool)))
            }
            Expression::BuiltinCall { func, args } => {
                self.check_builtin(*func, args, expected, expr.span)
            }
            Expression::FunctionCall { name, args } => {
                if let Some(struct_sig) = self.structs.get(name).cloned() {
                    if args.len() != struct_sig.fields.len() {
                        return Err(CompileError::type_error(
                            format!(
                                "{}() expected {} argument(s), got {}.",
                                name,
                                struct_sig.fields.len(),
                                args.len()
                            ),
                            expr.span,
                        ));
                    }
                    for (arg_expr, (field_name, expected_type)) in
                        args.iter().zip(struct_sig.fields.iter())
                    {
                        let actual = self.require_value(arg_expr, Some(expected_type))?;
                        if !actual.matches_expected(expected_type) {
                            return Err(CompileError::type_error(
                                format!(
                                    "Type mismatch for field '{}': expected '{}', got '{}'.",
                                    field_name,
                                    expected_type,
                                    actual.label()
                                ),
                                arg_expr.span.or(expr.span),
                            ));
                        }
                    }
                    return Ok(Some(ExprType::Exact(DataType::Struct(name.clone()))));
                }

                let sig = self.functions.get(name).cloned().ok_or_else(|| {
                    CompileError::type_error(format!("Unknown function '{}'.", name), expr.span)
                })?;

                if args.len() != sig.params.len() {
                    return Err(CompileError::type_error(
                        format!(
                            "{}() expected {} argument(s), got {}.",
                            name,
                            sig.params.len(),
                            args.len()
                        ),
                        expr.span,
                    ));
                }

                for (arg_expr, (param_name, expected_type)) in
                    args.iter().zip(sig.params.iter())
                {
                    let actual = self.require_value(arg_expr, Some(expected_type))?;
                    if !actual.matches_expected(expected_type) {
                        return Err(CompileError::type_error(
                            format!(
                                "Type mismatch for variable '{}': expected '{}', got '{}'.",
                                param_name,
                                expected_type,
                                actual.label()
                            ),
                            arg_expr.span.or(expr.span),
                        ));
                    }
                }

                Ok(sig.return_type.map(ExprType::Exact))
            }
            Expression::MemberAccess { object, member } => {
                if let Expression::Variable(e_name) = &object.node {
                    if self.lookup_var(e_name).is_none() {
                        if let Some(enum_sig) = self.enums.get(e_name) {
                            let Some(payload) = enum_sig.variants.get(member) else {
                                return Err(CompileError::type_error(
                                    format!("Enum '{}' has no variant '{}'.", e_name, member),
                                    expr.span,
                                ));
                            };
                            if !payload.is_empty() {
                                return Err(CompileError::type_error(
                                    format!(
                                        "{}.{}() expects {} argument(s), got 0.",
                                        e_name,
                                        member,
                                        payload.len()
                                    ),
                                    expr.span,
                                ));
                            }
                            return Ok(Some(ExprType::Exact(DataType::Enum(e_name.clone()))));
                        }
                    }
                }
                let obj_type = self.require_value(object, None)?;
                match obj_type {
                    ExprType::Exact(DataType::Struct(s_name)) => {
                        let sig = self.structs.get(&s_name).ok_or_else(|| {
                            CompileError::type_error(
                                format!("Unknown struct '{}'.", s_name),
                                object.span.or(expr.span),
                            )
                        })?;
                        let field_dt = sig
                            .fields
                            .iter()
                            .find(|(f_name, _)| f_name == member)
                            .map(|(_, dt)| dt.clone())
                            .ok_or_else(|| {
                                CompileError::type_error(
                                    format!("Struct '{}' has no field '{}'.", s_name, member),
                                    expr.span,
                                )
                            })?;
                        Ok(Some(ExprType::Exact(field_dt)))
                    }
                    ExprType::Dynamic => Ok(Some(ExprType::Dynamic)),
                    other => Err(CompileError::type_error(
                        format!(
                            "Unsupported attribute access '.{}' on type '{}' (use '*f' built-ins, struct fields, or an imported module).",
                            member,
                            other.label()
                        ),
                        expr.span,
                    )),
                }
            }
            Expression::MethodCall {
                object,
                method,
                args,
            } => {
                if let Expression::Variable(e_name) = &object.node {
                    if self.lookup_var(e_name).is_none() {
                        if let Some(enum_sig) = self.enums.get(e_name).cloned() {
                            let Some(payload_dts) = enum_sig.variants.get(method) else {
                                return Err(CompileError::type_error(
                                    format!("Enum '{}' has no variant '{}'.", e_name, method),
                                    expr.span,
                                ));
                            };
                            if args.len() != payload_dts.len() {
                                return Err(CompileError::type_error(
                                    format!(
                                        "{}.{}() expected {} argument(s), got {}.",
                                        e_name,
                                        method,
                                        payload_dts.len(),
                                        args.len()
                                    ),
                                    expr.span,
                                ));
                            }
                            for (idx, (arg_expr, expected_dt)) in
                                args.iter().zip(payload_dts.iter()).enumerate()
                            {
                                let actual = self.require_value(arg_expr, Some(expected_dt))?;
                                if !actual.matches_expected(expected_dt) {
                                    return Err(CompileError::type_error(
                                        format!(
                                            "Type mismatch for argument {} of {}.{}: expected '{}', got '{}'.",
                                            idx + 1,
                                            e_name,
                                            method,
                                            expected_dt,
                                            actual.label()
                                        ),
                                        arg_expr.span.or(expr.span),
                                    ));
                                }
                            }
                            return Ok(Some(ExprType::Exact(DataType::Enum(e_name.clone()))));
                        }
                    }
                }
                let obj_type = self.require_value(object, None)?;
                match obj_type {
                    ExprType::Exact(DataType::Struct(s_name)) => {
                        let struct_sig = self.structs.get(&s_name).cloned().ok_or_else(|| {
                            CompileError::type_error(
                                format!("Unknown struct '{}'.", s_name),
                                object.span.or(expr.span),
                            )
                        })?;
                        let method_sig =
                            struct_sig.methods.get(method).cloned().ok_or_else(|| {
                                CompileError::type_error(
                                    format!("Struct '{}' has no method '{}'.", s_name, method),
                                    expr.span,
                                )
                            })?;
                        if args.len() != method_sig.params.len() {
                            return Err(CompileError::type_error(
                                format!(
                                    "{}.{}() expected {} argument(s), got {}.",
                                    s_name,
                                    method,
                                    method_sig.params.len(),
                                    args.len()
                                ),
                                expr.span,
                            ));
                        }
                        for (arg_expr, (param_name, expected_type)) in
                            args.iter().zip(method_sig.params.iter())
                        {
                            let actual = self.require_value(arg_expr, Some(expected_type))?;
                            if !actual.matches_expected(expected_type) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Type mismatch for variable '{}': expected '{}', got '{}'.",
                                        param_name,
                                        expected_type,
                                        actual.label()
                                    ),
                                    arg_expr.span.or(expr.span),
                                ));
                            }
                        }
                        Ok(method_sig.return_type.map(ExprType::Exact))
                    }
                    ExprType::Dynamic => {
                        for arg_expr in args {
                            self.require_value(arg_expr, None)?;
                        }
                        Ok(Some(ExprType::Dynamic))
                    }
                    other => Err(CompileError::type_error(
                        format!(
                            "Unsupported method call '.{}()' on type '{}' (use '*f' built-ins, struct methods, or an imported module).",
                            method,
                            other.label()
                        ),
                        expr.span,
                    )),
                }
            }
        }
    }

    fn check_list_literal(
        &mut self,
        items: &[Spanned<Expression>],
        expected: Option<&DataType>,
        span: Option<Span>,
    ) -> Result<Option<ExprType>, CompileError> {
        let unwrapped = match expected {
            Some(DataType::Option(inner)) => Some(inner.as_ref()),
            other => other,
        };
        let expected_elem = match unwrapped {
            Some(DataType::List(inner)) => Some(inner.as_ref()),
            _ => None,
        };

        if items.is_empty() {
            let Some(elem) = expected_elem else {
                return Err(CompileError::type_error(
                    "Cannot infer element type of empty list literal '[]'; declare it with 'list[T]'.",
                    span,
                ));
            };
            return Ok(Some(ExprType::Exact(DataType::List(Box::new(elem.clone())))));
        }

        let first_type = self.require_value(&items[0], expected_elem)?;
        let elem_type = match (expected_elem, first_type) {
            (Some(exp), actual) => {
                if !actual.matches_expected(exp) {
                    return Err(CompileError::type_error(
                        format!(
                            "List element type mismatch: expected '{}', got '{}'.",
                            exp,
                            actual.label()
                        ),
                        items[0].span.or(span),
                    ));
                }
                exp.clone()
            }
            (None, ExprType::Exact(dt)) => dt,
            (None, ExprType::Dynamic | ExprType::ResultOk(_) | ExprType::ResultErr(_)) => {
                return Err(CompileError::type_error(
                    "Cannot infer list element type without explicit 'list[...]' annotation.",
                    items[0].span.or(span),
                ));
            }
        };

        for item in &items[1..] {
            let actual = self.require_value(item, Some(&elem_type))?;
            if !actual.matches_expected(&elem_type) {
                return Err(CompileError::type_error(
                    format!(
                        "List element type mismatch: expected '{}', got '{}'.",
                        elem_type,
                        actual.label()
                    ),
                    item.span.or(span),
                ));
            }
        }

        Ok(Some(ExprType::Exact(DataType::List(Box::new(elem_type)))))
    }

    fn check_dict_literal(
        &mut self,
        entries: &[(Spanned<Expression>, Spanned<Expression>)],
        expected: Option<&DataType>,
        span: Option<Span>,
    ) -> Result<Option<ExprType>, CompileError> {
        let unwrapped = match expected {
            Some(DataType::Option(inner)) => Some(inner.as_ref()),
            other => other,
        };
        let (expected_k, expected_v) = match unwrapped {
            Some(DataType::Dict(k, v)) => (Some(k.as_ref()), Some(v.as_ref())),
            _ => (None, None),
        };

        if entries.is_empty() {
            let (Some(k), Some(v)) = (expected_k, expected_v) else {
                return Err(CompileError::type_error(
                    "Cannot infer key/value types of empty dict literal '{}'; declare it with 'dict[K, V]'.",
                    span,
                ));
            };
            return Ok(Some(ExprType::Exact(DataType::Dict(
                Box::new(k.clone()),
                Box::new(v.clone()),
            ))));
        }

        let first_k = self.require_value(&entries[0].0, expected_k)?;
        let key_type = match (expected_k, first_k) {
            (Some(exp), actual) => {
                if !actual.matches_expected(exp) {
                    return Err(CompileError::type_error(
                        format!(
                            "Dict key type mismatch: expected '{}', got '{}'.",
                            exp,
                            actual.label()
                        ),
                        entries[0].0.span.or(span),
                    ));
                }
                exp.clone()
            }
            (None, ExprType::Exact(dt)) => {
                if !dt.is_valid_dict_key() {
                    return Err(CompileError::type_error(
                        format!(
                            "Unsupported dict key type '{}': keys must be 'str', 'int', or 'bool'.",
                            dt
                        ),
                        entries[0].0.span.or(span),
                    ));
                }
                dt
            }
            (None, ExprType::Dynamic | ExprType::ResultOk(_) | ExprType::ResultErr(_)) => {
                return Err(CompileError::type_error(
                    "Cannot infer dict key type from dynamic or Result expression.",
                    entries[0].0.span.or(span),
                ));
            }
        };

        let first_v = self.require_value(&entries[0].1, expected_v)?;
        let val_type = match (expected_v, first_v) {
            (Some(exp), actual) => {
                if !actual.matches_expected(exp) {
                    return Err(CompileError::type_error(
                        format!(
                            "Dict value type mismatch: expected '{}', got '{}'.",
                            exp,
                            actual.label()
                        ),
                        entries[0].1.span.or(span),
                    ));
                }
                exp.clone()
            }
            (None, ExprType::Exact(dt)) => dt,
            (None, ExprType::Dynamic | ExprType::ResultOk(_) | ExprType::ResultErr(_)) => {
                return Err(CompileError::type_error(
                    "Cannot infer dict value type without explicit 'dict[K, V]' annotation.",
                    entries[0].1.span.or(span),
                ));
            }
        };

        for (k_expr, v_expr) in &entries[1..] {
            let actual_k = self.require_value(k_expr, Some(&key_type))?;
            if !actual_k.matches_expected(&key_type) {
                return Err(CompileError::type_error(
                    format!(
                        "Dict key type mismatch: expected '{}', got '{}'.",
                        key_type,
                        actual_k.label()
                    ),
                    k_expr.span.or(span),
                ));
            }
            let actual_v = self.require_value(v_expr, Some(&val_type))?;
            if !actual_v.matches_expected(&val_type) {
                return Err(CompileError::type_error(
                    format!(
                        "Dict value type mismatch: expected '{}', got '{}'.",
                        val_type,
                        actual_v.label()
                    ),
                    v_expr.span.or(span),
                ));
            }
        }

        Ok(Some(ExprType::Exact(DataType::Dict(
            Box::new(key_type),
            Box::new(val_type),
        ))))
    }

    fn check_builtin(
        &mut self,
        func: BuiltinFn,
        args: &[Spanned<Expression>],
        expected: Option<&DataType>,
        span: Option<Span>,
    ) -> Result<Option<ExprType>, CompileError> {
        if func == BuiltinFn::Appendf {
            let target_type = self.require_value(&args[0], None)?;
            let elem_type = match target_type {
                ExprType::Exact(DataType::List(inner)) => *inner,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for appendf(): expected 'list[T]', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            };
            let val_type = self.require_value(&args[1], Some(&elem_type))?;
            if !val_type.matches_expected(&elem_type) {
                return Err(CompileError::type_error(
                    format!(
                        "Invalid argument type for appendf(): expected '{}', got '{}'.",
                        elem_type,
                        val_type.label()
                    ),
                    args[1].span.or(span),
                ));
            }
            return Ok(None);
        }

        if func == BuiltinFn::Sortf {
            let target_type = self.require_value(&args[0], None)?;
            match target_type {
                ExprType::Exact(DataType::List(inner)) => match *inner {
                    DataType::Int | DataType::Float | DataType::Str | DataType::Bool => Ok(()),
                    other => Err(CompileError::type_error(
                        format!("Cannot sort list of element type '{}'.", other),
                        args[0].span.or(span),
                    )),
                },
                ExprType::Dynamic => Ok(()),
                other => Err(CompileError::type_error(
                    format!(
                        "Invalid argument type for sortf(): expected 'list[T]', got '{}'.",
                        other.label()
                    ),
                    args[0].span.or(span),
                )),
            }?;
            return Ok(None);
        }

        if func == BuiltinFn::Writef {
            let path_t = self.require_value(&args[0], Some(&DataType::Str))?;
            if !path_t.matches_expected(&DataType::Str) {
                return Err(CompileError::type_error(
                    format!(
                        "Invalid argument type for writef(): expected 'str', got '{}'.",
                        path_t.label()
                    ),
                    args[0].span.or(span),
                ));
            }
            let content_t = self.require_value(&args[1], Some(&DataType::Str))?;
            if !content_t.matches_expected(&DataType::Str) {
                return Err(CompileError::type_error(
                    format!(
                        "Invalid argument type for writef(): expected 'str', got '{}'.",
                        content_t.label()
                    ),
                    args[1].span.or(span),
                ));
            }
            return Ok(None);
        }

        if func == BuiltinFn::Ok || func == BuiltinFn::Err {
            let unwrapped_expected = match expected {
                Some(DataType::Option(inner)) => Some(inner.as_ref()),
                other => other,
            };
            let exp_inner = match (func, unwrapped_expected) {
                (BuiltinFn::Ok, Some(DataType::Result(ok_dt, _))) => Some(ok_dt.as_ref()),
                (BuiltinFn::Err, Some(DataType::Result(_, err_dt))) => Some(err_dt.as_ref()),
                _ => None,
            };
            let val_t = self.require_value(&args[0], exp_inner)?;
            return match (unwrapped_expected, val_t) {
                (Some(DataType::Result(ok_dt, err_dt)), actual)
                    if (func == BuiltinFn::Ok && actual.matches_expected(ok_dt))
                        || (func == BuiltinFn::Err && actual.matches_expected(err_dt)) =>
                {
                    Ok(Some(ExprType::Exact(DataType::Result(
                        ok_dt.clone(),
                        err_dt.clone(),
                    ))))
                }
                (_, ExprType::Exact(dt)) => {
                    let wrapped = if func == BuiltinFn::Ok {
                        ExprType::ResultOk(dt)
                    } else {
                        ExprType::ResultErr(dt)
                    };
                    Ok(Some(wrapped))
                }
                (_, ExprType::Dynamic) => Ok(Some(ExprType::Dynamic)),
                (_, other) => Err(CompileError::type_error(
                    format!(
                        "Invalid argument type inside {}(): got '{}'.",
                        func.as_str(),
                        other.label()
                    ),
                    args[0].span.or(span),
                )),
            };
        }

        let mut arg_types = Vec::with_capacity(args.len());
        for arg in args {
            arg_types.push(self.require_value(arg, None)?);
        }

        let result = match func {
            BuiltinFn::Inputf | BuiltinFn::Strf => ExprType::Exact(DataType::Str),
            BuiltinFn::Typef => ExprType::Exact(DataType::Type),
            BuiltinFn::Boolf => ExprType::Exact(DataType::Bool),
            BuiltinFn::Lenf => {
                match &arg_types[0] {
                    ExprType::Exact(DataType::Str | DataType::List(_) | DataType::Dict(_, _))
                    | ExprType::Dynamic => {}
                    other => {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for lenf(): expected 'str, list, or dict', got '{}'.",
                                other.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                }
                ExprType::Exact(DataType::Int)
            }
            BuiltinFn::Intf => {
                if let Some(t) = arg_types.first() {
                    if !matches!(
                        t,
                        ExprType::Exact(DataType::Str | DataType::Int | DataType::Float)
                            | ExprType::Dynamic
                    ) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for intf(): expected 'str, int, or float', got '{}'.",
                                t.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                }
                ExprType::Exact(DataType::Int)
            }
            BuiltinFn::Floatf => {
                if let Some(t) = arg_types.first() {
                    if !matches!(
                        t,
                        ExprType::Exact(DataType::Str | DataType::Int | DataType::Float)
                            | ExprType::Dynamic
                    ) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for floatf(): expected 'str, int, or float', got '{}'.",
                                t.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                }
                ExprType::Exact(DataType::Float)
            }
            BuiltinFn::Absf => match &arg_types[0] {
                ExprType::Exact(DataType::Int) => ExprType::Exact(DataType::Int),
                ExprType::Exact(DataType::Float) => ExprType::Exact(DataType::Float),
                ExprType::Dynamic => ExprType::Dynamic,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for absf(): expected 'int or float', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::Powf => {
                if args.len() == 3 {
                    for (idx, t) in arg_types.iter().enumerate() {
                        if !t.matches_expected(&DataType::Int) {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid argument type for powf(): expected 'int', got '{}'.",
                                    t.label()
                                ),
                                args[idx].span.or(span),
                            ));
                        }
                    }
                    ExprType::Exact(DataType::Int)
                } else {
                    check_binary_types(
                        BinaryOp::Pow,
                        arg_types[0].clone(),
                        arg_types[1].clone(),
                        &args[1],
                        span,
                    )?
                }
            }
            BuiltinFn::Minf | BuiltinFn::Maxf => {
                let mut has_float = false;
                let mut has_dynamic = false;
                for (idx, t) in arg_types.iter().enumerate() {
                    match t {
                        ExprType::Exact(DataType::Int) => {}
                        ExprType::Exact(DataType::Float) => has_float = true,
                        ExprType::Dynamic => has_dynamic = true,
                        other => {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid argument type for {}(): expected 'int or float', got '{}'.",
                                    func.as_str(),
                                    other.label()
                                ),
                                args[idx].span.or(span),
                            ));
                        }
                    }
                }
                if has_dynamic {
                    ExprType::Dynamic
                } else if has_float {
                    ExprType::Exact(DataType::Float)
                } else {
                    ExprType::Exact(DataType::Int)
                }
            }
            BuiltinFn::Popf => {
                let elem_type = match &arg_types[0] {
                    ExprType::Exact(DataType::List(inner)) => ExprType::Exact((**inner).clone()),
                    ExprType::Dynamic => ExprType::Dynamic,
                    other => {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for popf(): expected 'list[T]', got '{}'.",
                                other.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                };
                if let Some(idx_t) = arg_types.get(1) {
                    if !idx_t.matches_expected(&DataType::Int) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for popf(): expected 'int', got '{}'.",
                                idx_t.label()
                            ),
                            args[1].span.or(span),
                        ));
                    }
                }
                elem_type
            }
            BuiltinFn::Splitf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for splitf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                if let Some(sep_t) = arg_types.get(1) {
                    if !sep_t.matches_expected(&DataType::Str) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for splitf(): expected 'str', got '{}'.",
                                sep_t.label()
                            ),
                            args[1].span.or(span),
                        ));
                    }
                }
                ExprType::Exact(DataType::List(Box::new(DataType::Str)))
            }
            BuiltinFn::Joinf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for joinf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                let expected_items = DataType::List(Box::new(DataType::Str));
                if !arg_types[1].matches_expected(&expected_items) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for joinf(): expected 'list[str]', got '{}'.",
                            arg_types[1].label()
                        ),
                        args[1].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::Trimf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for trimf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::Keysf => match &arg_types[0] {
                ExprType::Exact(DataType::Dict(k, _)) => {
                    ExprType::Exact(DataType::List(k.clone()))
                }
                ExprType::Dynamic => ExprType::Dynamic,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for keysf(): expected 'dict[K, V]', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::Valuesf => match &arg_types[0] {
                ExprType::Exact(DataType::Dict(_, v)) => {
                    ExprType::Exact(DataType::List(v.clone()))
                }
                ExprType::Dynamic => ExprType::Dynamic,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for valuesf(): expected 'dict[K, V]', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::Getf => match &arg_types[0] {
                ExprType::Exact(DataType::Dict(k, v)) => {
                    if !arg_types[1].matches_expected(k) {
                        return Err(CompileError::type_error(
                            format!(
                                "Dict key must be '{}', got '{}'.",
                                k,
                                arg_types[1].label()
                            ),
                            args[1].span.or(span),
                        ));
                    }
                    ExprType::Exact(DataType::Option(v.clone()))
                }
                ExprType::Dynamic => ExprType::Dynamic,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for getf(): expected 'dict[K, V]', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::Unwrapf => match &arg_types[0] {
                ExprType::Exact(DataType::Option(inner)) => {
                    if let Some(default_t) = arg_types.get(1) {
                        if !default_t.matches_expected(inner) {
                            return Err(CompileError::type_error(
                                format!(
                                    "Invalid default type for unwrapf(): expected '{}', got '{}'.",
                                    inner,
                                    default_t.label()
                                ),
                                args[1].span.or(span),
                            ));
                        }
                    }
                    ExprType::Exact((**inner).clone())
                }
                ExprType::Dynamic => ExprType::Dynamic,
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for unwrapf(): expected 'Option[T]', got '{}'.",
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::Formatf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for formatf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                if let Expression::StringLiteral(template) = &args[0].node {
                    let expected_slots = crate::shared::formatting::count_format_placeholders(template)
                        .map_err(|msg| CompileError::type_error(msg, args[0].span.or(span)))?;
                    let actual_args = args.len() - 1;
                    if expected_slots != actual_args {
                        return Err(CompileError::type_error(
                            format!(
                                "formatf() template expects {} argument(s), got {}.",
                                expected_slots, actual_args
                            ),
                            span,
                        ));
                    }
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::Replacef => {
                for (idx, t) in arg_types.iter().enumerate() {
                    if !t.matches_expected(&DataType::Str) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for replacef(): expected 'str', got '{}'.",
                                t.label()
                            ),
                            args[idx].span.or(span),
                        ));
                    }
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::Upperf | BuiltinFn::Lowerf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for {}(): expected 'str', got '{}'.",
                            func.as_str(),
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::Argsf => ExprType::Exact(DataType::List(Box::new(DataType::Str))),
            BuiltinFn::Envf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for envf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Option(Box::new(DataType::Str)))
            }
            BuiltinFn::Existsf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for existsf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Bool)
            }
            BuiltinFn::Readf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for readf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Str)
            }
            BuiltinFn::IsOkf | BuiltinFn::IsErrf => match &arg_types[0] {
                ExprType::Exact(DataType::Result(_, _))
                | ExprType::ResultOk(_)
                | ExprType::ResultErr(_)
                | ExprType::Dynamic => ExprType::Exact(DataType::Bool),
                other => {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for {}(): expected 'Result[T, E]', got '{}'.",
                            func.as_str(),
                            other.label()
                        ),
                        args[0].span.or(span),
                    ));
                }
            },
            BuiltinFn::UnwrapOkf => {
                if args.len() == 1 {
                    if let Expression::Variable(var_name) = &args[0].node {
                        if self.result_states.get(var_name) == Some(&ResultState::ProvenErr) {
                            return Err(CompileError::type_error(
                                format!(
                                    "Cannot call unwrap_okf() on '{}': '{}' is narrowed to Err[...] in this branch.",
                                    var_name, var_name
                                ),
                                span,
                            ));
                        }
                    }
                }
                match &arg_types[0] {
                    ExprType::Exact(DataType::Result(ok_dt, _)) => {
                        if let Some(default_t) = arg_types.get(1) {
                            if !default_t.matches_expected(ok_dt) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Invalid default type for unwrap_okf(): expected '{}', got '{}'.",
                                        ok_dt,
                                        default_t.label()
                                    ),
                                    args[1].span.or(span),
                                ));
                            }
                        }
                        ExprType::Exact((**ok_dt).clone())
                    }
                    ExprType::ResultOk(ok_dt) => {
                        if let Some(default_t) = arg_types.get(1) {
                            if !default_t.matches_expected(ok_dt) {
                                return Err(CompileError::type_error(
                                    format!(
                                        "Invalid default type for unwrap_okf(): expected '{}', got '{}'.",
                                        ok_dt,
                                        default_t.label()
                                    ),
                                    args[1].span.or(span),
                                ));
                            }
                        }
                        ExprType::Exact(ok_dt.clone())
                    }
                    ExprType::ResultErr(_) => {
                        if let Some(default_t) = arg_types.get(1) {
                            default_t.clone()
                        } else {
                            return Err(CompileError::type_error(
                                "Cannot call unwrap_okf() on Err[...] without a default.",
                                span,
                            ));
                        }
                    }
                    ExprType::Dynamic => ExprType::Dynamic,
                    other => {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for unwrap_okf(): expected 'Result[T, E]', got '{}'.",
                                other.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                }
            }
            BuiltinFn::UnwrapErrf => {
                if let Expression::Variable(var_name) = &args[0].node {
                    if self.result_states.get(var_name) == Some(&ResultState::ProvenOk) {
                        return Err(CompileError::type_error(
                            format!(
                                "Cannot call unwrap_errf() on '{}': '{}' is narrowed to Ok[...] in this branch.",
                                var_name, var_name
                            ),
                            span,
                        ));
                    }
                }
                match &arg_types[0] {
                    ExprType::Exact(DataType::Result(_, err_dt)) => {
                        ExprType::Exact((**err_dt).clone())
                    }
                    ExprType::ResultErr(err_dt) => ExprType::Exact(err_dt.clone()),
                    ExprType::ResultOk(_) => {
                        return Err(CompileError::type_error(
                            "Cannot call unwrap_errf() on Ok[...].",
                            span,
                        ));
                    }
                    ExprType::Dynamic => ExprType::Dynamic,
                    other => {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for unwrap_errf(): expected 'Result[T, E]', got '{}'.",
                                other.label()
                            ),
                            args[0].span.or(span),
                        ));
                    }
                }
            }
            BuiltinFn::TryReadf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for try_readf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Result(
                    Box::new(DataType::Str),
                    Box::new(DataType::Str),
                ))
            }
            BuiltinFn::TryIntf => {
                if !arg_types[0].matches_expected(&DataType::Str) {
                    return Err(CompileError::type_error(
                        format!(
                            "Invalid argument type for try_intf(): expected 'str', got '{}'.",
                            arg_types[0].label()
                        ),
                        args[0].span.or(span),
                    ));
                }
                ExprType::Exact(DataType::Result(
                    Box::new(DataType::Int),
                    Box::new(DataType::Str),
                ))
            }
            BuiltinFn::Appendf
            | BuiltinFn::Sortf
            | BuiltinFn::Writef
            | BuiltinFn::Ok
            | BuiltinFn::Err => {
                unreachable!("handled above")
            }
        };

        Ok(Some(result))
    }
}

fn check_binary_types(
    op: BinaryOp,
    lhs: ExprType,
    rhs: ExprType,
    right_expr: &Spanned<Expression>,
    span: Option<Span>,
) -> Result<ExprType, CompileError> {
    if matches!(op, BinaryOp::And | BinaryOp::Or) {
        return Ok(match (lhs, rhs) {
            (ExprType::Exact(a), ExprType::Exact(b)) if a == b => ExprType::Exact(a),
            (ExprType::Exact(DataType::Int), ExprType::Exact(DataType::Float))
            | (ExprType::Exact(DataType::Float), ExprType::Exact(DataType::Int)) => {
                ExprType::Exact(DataType::Float)
            }
            _ => ExprType::Dynamic,
        });
    }

    match (lhs, rhs) {
        (ExprType::Dynamic, _) | (_, ExprType::Dynamic) => Ok(ExprType::Dynamic),
        (ExprType::Exact(l), ExprType::Exact(r)) => {
            if op == BinaryOp::Add && l == DataType::Str && r == DataType::Str {
                return Ok(ExprType::Exact(DataType::Str));
            }
            if op == BinaryOp::Add {
                if let (DataType::List(a), DataType::List(b)) = (&l, &r) {
                    if a == b {
                        return Ok(ExprType::Exact(DataType::List(a.clone())));
                    }
                }
            }
            if is_numeric(&l) && is_numeric(&r) {
                if op == BinaryOp::Div {
                    return Ok(ExprType::Exact(DataType::Float));
                }
                if op == BinaryOp::Pow
                    && l == DataType::Int
                    && r == DataType::Int
                    && is_negative_int_literal(right_expr)
                {
                    return Ok(ExprType::Exact(DataType::Float));
                }
                if l == DataType::Float || r == DataType::Float {
                    return Ok(ExprType::Exact(DataType::Float));
                }
                return Ok(ExprType::Exact(DataType::Int));
            }
            Err(CompileError::type_error(
                format!(
                    "Unsupported operand type(s) for '{}': '{}' and '{}'.",
                    binary_op_symbol(op),
                    l,
                    r
                ),
                span,
            ))
        }
        (l, r) => Err(CompileError::type_error(
            format!(
                "Unsupported operand type(s) for '{}': '{}' and '{}'.",
                binary_op_symbol(op),
                l.label(),
                r.label()
            ),
            span,
        )),
    }
}

fn check_compare_types(
    op: CompareOp,
    lhs: &ExprType,
    rhs: &ExprType,
    span: Option<Span>,
) -> Result<(), CompileError> {
    if matches!(op, CompareOp::In | CompareOp::NotIn) {
        return match (lhs, rhs) {
            (_, ExprType::Dynamic) | (ExprType::Dynamic, _) => Ok(()),
            (ExprType::Exact(l), ExprType::Exact(DataType::Str)) => {
                if *l == DataType::Str {
                    Ok(())
                } else {
                    Err(CompileError::type_error(
                        format!("'in <str>' requires string as left operand, not '{}'.", l),
                        span,
                    ))
                }
            }
            (lhs_t, ExprType::Exact(DataType::List(inner))) => {
                if lhs_t.matches_expected(inner)
                    || matches!(lhs_t, ExprType::Exact(l) if is_numeric(l) && is_numeric(inner))
                {
                    Ok(())
                } else {
                    Err(CompileError::type_error(
                        format!(
                            "Cannot check '{}' membership in 'list[{}]'.",
                            lhs_t.label(),
                            inner
                        ),
                        span,
                    ))
                }
            }
            (ExprType::Exact(l), ExprType::Exact(DataType::Dict(k, v))) => {
                if l == k.as_ref() {
                    Ok(())
                } else {
                    Err(CompileError::type_error(
                        format!(
                            "Cannot check '{}' key membership in 'dict[{}, {}]'.",
                            l, k, v
                        ),
                        span,
                    ))
                }
            }
            (_, ExprType::Exact(r)) => Err(CompileError::type_error(
                format!("Argument of type '{}' is not iterable for 'in'.", r),
                span,
            )),
            (_, r) => Err(CompileError::type_error(
                format!(
                    "Argument of type '{}' is not iterable for 'in'.",
                    r.label()
                ),
                span,
            )),
        };
    }

    if matches!(op, CompareOp::Eq | CompareOp::Ne) {
        return Ok(());
    }

    match (lhs, rhs) {
        (ExprType::Dynamic, _) | (_, ExprType::Dynamic) => Ok(()),
        (ExprType::Exact(l), ExprType::Exact(r)) => {
            if (is_numeric(l) && is_numeric(r))
                || (*l == DataType::Str && *r == DataType::Str)
                || (*l == DataType::Bool && *r == DataType::Bool)
            {
                Ok(())
            } else {
                Err(CompileError::type_error(
                    format!(
                        "Unsupported operand type(s) for '{}': '{}' and '{}'.",
                        compare_op_symbol(op),
                        l,
                        r
                    ),
                    span,
                ))
            }
        }
        (l, r) => Err(CompileError::type_error(
            format!(
                "Unsupported operand type(s) for '{}': '{}' and '{}'.",
                compare_op_symbol(op),
                l.label(),
                r.label()
            ),
            span,
        )),
    }
}

fn is_numeric(dt: &DataType) -> bool {
    matches!(dt, DataType::Int | DataType::Float)
}

fn is_negative_int_literal(expr: &Spanned<Expression>) -> bool {
    match &expr.node {
        Expression::IntLiteral(n) => *n < 0,
        Expression::Unary {
            op: UnaryOp::Minus,
            operand,
        } => matches!(operand.node, Expression::IntLiteral(n) if n > 0),
        _ => false,
    }
}

fn collect_unique_bindings<'a>(
    pairs: impl Iterator<Item = (&'a String, &'a DataType)>,
    span: Option<Span>,
) -> Result<Vec<(String, DataType)>, CompileError> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (name, dt) in pairs {
        if name == "_" {
            continue;
        }
        if !seen.insert(name.clone()) {
            return Err(CompileError::type_error(
                format!("Duplicate binding '{}' in match pattern.", name),
                span,
            ));
        }
        out.push((name.clone(), dt.clone()));
    }
    Ok(out)
}

fn block_definitely_returns(body: &[Spanned<ASTNode>]) -> bool {
    body.iter().any(statement_definitely_returns)
}

fn statement_definitely_returns(stmt: &Spanned<ASTNode>) -> bool {
    match &stmt.node {
        ASTNode::Return(_) => true,
        ASTNode::If {
            branches,
            else_body: Some(else_stmts),
        } => {
            branches
                .iter()
                .all(|(_, branch_body)| block_definitely_returns(branch_body))
                && block_definitely_returns(else_stmts)
        }
        ASTNode::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|arm| block_definitely_returns(&arm.body))
        }
        _ => false,
    }
}

fn block_definitely_exits(body: &[Spanned<ASTNode>]) -> bool {
    body.iter().any(statement_definitely_exits)
}

fn statement_definitely_exits(stmt: &Spanned<ASTNode>) -> bool {
    match &stmt.node {
        ASTNode::Return(_) | ASTNode::Break | ASTNode::Continue => true,
        ASTNode::If {
            branches,
            else_body: Some(else_stmts),
        } => {
            branches
                .iter()
                .all(|(_, branch_body)| block_definitely_exits(branch_body))
                && block_definitely_exits(else_stmts)
        }
        ASTNode::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|arm| block_definitely_exits(&arm.body))
        }
        _ => false,
    }
}

fn collect_not_none_vars(expr: &Spanned<Expression>, out: &mut Vec<String>) {
    match &expr.node {
        Expression::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            collect_not_none_vars(left, out);
            collect_not_none_vars(right, out);
        }
        Expression::Comparison { left, comparisons } if comparisons.len() == 1 => {
            let (op, rhs) = &comparisons[0];
            if *op == CompareOp::Ne {
                match (&left.node, &rhs.node) {
                    (Expression::Variable(name), Expression::NoneLiteral)
                    | (Expression::NoneLiteral, Expression::Variable(name)) => {
                        out.push(name.clone());
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn extract_is_none_var(expr: &Spanned<Expression>) -> Option<String> {
    if let Expression::Comparison { left, comparisons } = &expr.node {
        if comparisons.len() == 1 && comparisons[0].0 == CompareOp::Eq {
            return match (&left.node, &comparisons[0].1.node) {
                (Expression::Variable(name), Expression::NoneLiteral)
                | (Expression::NoneLiteral, Expression::Variable(name)) => Some(name.clone()),
                _ => None,
            };
        }
    }
    None
}

fn extract_single_result_check(expr: &Spanned<Expression>) -> Option<(String, ResultState)> {
    match &expr.node {
        Expression::BuiltinCall {
            func: BuiltinFn::IsOkf,
            args,
        } => {
            if let [arg] = args.as_slice() {
                if let Expression::Variable(name) = &arg.node {
                    return Some((name.clone(), ResultState::ProvenOk));
                }
            }
            None
        }
        Expression::BuiltinCall {
            func: BuiltinFn::IsErrf,
            args,
        } => {
            if let [arg] = args.as_slice() {
                if let Expression::Variable(name) = &arg.node {
                    return Some((name.clone(), ResultState::ProvenErr));
                }
            }
            None
        }
        Expression::Unary {
            op: UnaryOp::Not,
            operand,
        } => extract_single_result_check(operand).map(|(n, s)| (n, s.negated())),
        _ => None,
    }
}

fn collect_result_checks(expr: &Spanned<Expression>, out: &mut Vec<(String, ResultState)>) {
    match &expr.node {
        Expression::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => {
            collect_result_checks(left, out);
            collect_result_checks(right, out);
        }
        _ => {
            if let Some(pair) = extract_single_result_check(expr) {
                out.push(pair);
            }
        }
    }
}

fn binary_op_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::FloorDiv => "//",
        BinaryOp::Mod => "%",
        BinaryOp::Pow => "**",
        BinaryOp::And => "and",
        BinaryOp::Or => "or",
    }
}

fn compare_op_symbol(op: CompareOp) -> &'static str {
    match op {
        CompareOp::Eq => "==",
        CompareOp::Ne => "!=",
        CompareOp::Lt => "<",
        CompareOp::Le => "<=",
        CompareOp::Gt => ">",
        CompareOp::Ge => ">=",
        CompareOp::In => "in",
        CompareOp::NotIn => "not in",
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ConstVal {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl ConstVal {
    fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::Float(f) => *f != 0.0,
            Self::Str(s) => !s.is_empty(),
        }
    }
}

/// Evaluates pure literal/constant expressions at compile time for static contract & bounds checks.
fn eval_const_expr(expr: &Spanned<Expression>) -> Option<ConstVal> {
    match &expr.node {
        Expression::BoolLiteral(b) => Some(ConstVal::Bool(*b)),
        Expression::IntLiteral(n) => Some(ConstVal::Int(*n)),
        Expression::FloatLiteral(f) => Some(ConstVal::Float(*f)),
        Expression::StringLiteral(s) => Some(ConstVal::Str(s.clone())),
        Expression::Unary { op, operand } => {
            let val = eval_const_expr(operand)?;
            match (op, val) {
                (UnaryOp::Not, v) => Some(ConstVal::Bool(!v.is_truthy())),
                (UnaryOp::Plus, ConstVal::Int(n)) => Some(ConstVal::Int(n)),
                (UnaryOp::Plus, ConstVal::Float(f)) => Some(ConstVal::Float(f)),
                (UnaryOp::Minus, ConstVal::Int(n)) => n.checked_neg().map(ConstVal::Int),
                (UnaryOp::Minus, ConstVal::Float(f)) => Some(ConstVal::Float(-f)),
                _ => None,
            }
        }
        Expression::Binary { op, left, right } => {
            let lhs = eval_const_expr(left)?;
            match op {
                BinaryOp::And => {
                    if !lhs.is_truthy() {
                        Some(lhs)
                    } else {
                        eval_const_expr(right)
                    }
                }
                BinaryOp::Or => {
                    if lhs.is_truthy() {
                        Some(lhs)
                    } else {
                        eval_const_expr(right)
                    }
                }
                _ => {
                    let rhs = eval_const_expr(right)?;
                    eval_const_binary(*op, lhs, rhs)
                }
            }
        }
        Expression::Comparison { left, comparisons } => {
            let mut prev = eval_const_expr(left)?;
            for (op, rhs_expr) in comparisons {
                let next = eval_const_expr(rhs_expr)?;
                if !eval_const_compare(*op, &prev, &next)? {
                    return Some(ConstVal::Bool(false));
                }
                prev = next;
            }
            Some(ConstVal::Bool(true))
        }
        _ => None,
    }
}

fn eval_const_binary(op: BinaryOp, lhs: ConstVal, rhs: ConstVal) -> Option<ConstVal> {
    match (op, lhs, rhs) {
        (BinaryOp::Add, ConstVal::Str(a), ConstVal::Str(b)) => Some(ConstVal::Str(a + &b)),
        (BinaryOp::Add, ConstVal::Int(a), ConstVal::Int(b)) => a.checked_add(b).map(ConstVal::Int),
        (BinaryOp::Sub, ConstVal::Int(a), ConstVal::Int(b)) => a.checked_sub(b).map(ConstVal::Int),
        (BinaryOp::Mul, ConstVal::Int(a), ConstVal::Int(b)) => a.checked_mul(b).map(ConstVal::Int),
        (BinaryOp::Div, ConstVal::Int(a), ConstVal::Int(b)) => {
            (b != 0).then(|| ConstVal::Float(a as f64 / b as f64))
        }
        (BinaryOp::FloorDiv, ConstVal::Int(a), ConstVal::Int(b)) => {
            if b == 0 {
                return None;
            }
            let d = a.checked_div(b)?;
            let r = a.checked_rem(b)?;
            Some(ConstVal::Int(if r != 0 && (r < 0) != (b < 0) {
                d.checked_sub(1)?
            } else {
                d
            }))
        }
        (BinaryOp::Mod, ConstVal::Int(a), ConstVal::Int(b)) => {
            if b == 0 {
                return None;
            }
            let r = a.checked_rem(b)?;
            Some(ConstVal::Int(if r != 0 && (r < 0) != (b < 0) {
                r.checked_add(b)?
            } else {
                r
            }))
        }
        (BinaryOp::Pow, ConstVal::Int(a), ConstVal::Int(b)) if b >= 0 => {
            u32::try_from(b).ok().and_then(|exp| a.checked_pow(exp)).map(ConstVal::Int)
        }
        _ => None,
    }
}

fn eval_const_compare(op: CompareOp, lhs: &ConstVal, rhs: &ConstVal) -> Option<bool> {
    if matches!(op, CompareOp::In | CompareOp::NotIn) {
        return match (lhs, rhs) {
            (ConstVal::Str(sub), ConstVal::Str(haystack)) => {
                let found = haystack.contains(sub.as_str());
                Some(if op == CompareOp::In { found } else { !found })
            }
            _ => None,
        };
    }

    match (lhs, rhs) {
        (ConstVal::Int(a), ConstVal::Int(b)) => Some(match op {
            CompareOp::Eq => a == b,
            CompareOp::Ne => a != b,
            CompareOp::Lt => a < b,
            CompareOp::Le => a <= b,
            CompareOp::Gt => a > b,
            CompareOp::Ge => a >= b,
            CompareOp::In | CompareOp::NotIn => unreachable!(),
        }),
        (ConstVal::Bool(a), ConstVal::Bool(b)) => Some(match op {
            CompareOp::Eq => a == b,
            CompareOp::Ne => a != b,
            CompareOp::Lt => !a && *b,
            CompareOp::Le => *a <= *b,
            CompareOp::Gt => *a && !b,
            CompareOp::Ge => *a >= *b,
            CompareOp::In | CompareOp::NotIn => unreachable!(),
        }),
        (ConstVal::Str(a), ConstVal::Str(b)) => Some(match op {
            CompareOp::Eq => a == b,
            CompareOp::Ne => a != b,
            CompareOp::Lt => a < b,
            CompareOp::Le => a <= b,
            CompareOp::Gt => a > b,
            CompareOp::Ge => a >= b,
            CompareOp::In | CompareOp::NotIn => unreachable!(),
        }),
        (ConstVal::Float(a), ConstVal::Float(b)) => match op {
            CompareOp::Eq => Some(a == b),
            CompareOp::Ne => Some(a != b),
            CompareOp::Lt => Some(a < b),
            CompareOp::Le => Some(a <= b),
            CompareOp::Gt => Some(a > b),
            CompareOp::Ge => Some(a >= b),
            CompareOp::In | CompareOp::NotIn => unreachable!(),
        },
        (ConstVal::Int(a), ConstVal::Float(b)) => {
            eval_const_compare(op, &ConstVal::Float(*a as f64), &ConstVal::Float(*b))
        }
        (ConstVal::Float(a), ConstVal::Int(b)) => {
            eval_const_compare(op, &ConstVal::Float(*a), &ConstVal::Float(*b as f64))
        }
        _ => match op {
            CompareOp::Eq => Some(false),
            CompareOp::Ne => Some(true),
            _ => None,
        },
    }
}
