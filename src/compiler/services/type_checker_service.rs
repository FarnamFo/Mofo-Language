use std::collections::HashMap;
use std::str::FromStr;

use crate::compiler::domain::entities::ast::{
    ASTNode, BinaryOp, BuiltinFn, CompareOp, Expression, Parameter, Program, Spanned, UnaryOp,
};
use crate::compiler::domain::entities::token::Span;
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::shared::enums::DataType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExprType {
    Exact(DataType),
    Dynamic,
}

impl ExprType {
    fn matches_expected(self, expected: DataType) -> bool {
        match self {
            Self::Exact(actual) => actual == expected,
            Self::Dynamic => true,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Exact(dt) => dt.as_str(),
            Self::Dynamic => "dynamic",
        }
    }
}

#[derive(Debug, Clone)]
struct FunctionSig {
    params: Vec<(String, DataType)>,
    return_type: Option<DataType>,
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

        // Pre-register top-level function signatures so forward/mutual calls typecheck.
        for stmt in &program.statements {
            if let ASTNode::FunctionDef {
                name,
                params,
                return_type,
                ..
            } = &stmt.node
            {
                let sig = TypeEnv::build_signature(params, return_type.as_deref(), stmt.span)?;
                checker.functions.insert(name.clone(), sig);
            }
        }

        checker.check_block(&program.statements)
    }
}

struct TypeEnv {
    globals: HashMap<String, DataType>,
    locals: Option<HashMap<String, DataType>>,
    functions: HashMap<String, FunctionSig>,
    current_fn_name: Option<String>,
    current_return_type: Option<Option<DataType>>,
}

impl TypeEnv {
    fn new() -> Self {
        Self {
            globals: HashMap::new(),
            locals: None,
            functions: HashMap::new(),
            current_fn_name: None,
            current_return_type: None,
        }
    }

    fn build_signature(
        params: &[Parameter],
        return_type: Option<&str>,
        span: Option<Span>,
    ) -> Result<FunctionSig, CompileError> {
        let mut parsed_params = Vec::with_capacity(params.len());
        for param in params {
            let dt = DataType::from_str(&param.var_type)
                .map_err(|msg| CompileError::type_error(msg, span))?;
            parsed_params.push((param.name.clone(), dt));
        }

        let parsed_return = match return_type {
            Some(rt) => Some(
                DataType::from_str(rt).map_err(|msg| CompileError::type_error(msg, span))?,
            ),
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
            .and_then(|locs| locs.get(name).copied())
            .or_else(|| self.globals.get(name).copied())
    }

    fn declare_var(&mut self, name: String, dt: DataType) {
        if let Some(locs) = &mut self.locals {
            locs.insert(name, dt);
        } else {
            self.globals.insert(name, dt);
        }
    }

    fn snapshot_scope(&self) -> (HashMap<String, DataType>, Option<HashMap<String, DataType>>) {
        (self.globals.clone(), self.locals.clone())
    }

    fn restore_scope(
        &mut self,
        snapshot: (HashMap<String, DataType>, Option<HashMap<String, DataType>>),
    ) {
        self.globals = snapshot.0;
        self.locals = snapshot.1;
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
                self.require_value(expr)?;
                Ok(())
            }
            ASTNode::Assert { condition, message } => {
                let cond_type = self.require_value(condition)?;
                if !cond_type.matches_expected(DataType::Bool) {
                    return Err(CompileError::type_error(
                        format!(
                            "assertf() condition must be 'bool', got '{}'.",
                            cond_type.label()
                        ),
                        condition.span.or(stmt.span),
                    ));
                }
                if let Some(msg_expr) = message {
                    self.require_value(msg_expr)?;
                }
                Ok(())
            }
            ASTNode::ExpressionStatement(expr) => {
                self.check_expr(expr)?;
                Ok(())
            }
            ASTNode::Assignment {
                name,
                var_type,
                value,
            } => {
                let expected = DataType::from_str(var_type)
                    .map_err(|msg| CompileError::type_error(msg, stmt.span))?;
                let actual = self.require_value(value)?;
                if !actual.matches_expected(expected) {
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

                let rhs = self.require_value(value)?;
                let resulting = match op {
                    None => rhs,
                    Some(bin_op) => {
                        check_binary_types(*bin_op, ExprType::Exact(existing), rhs, value, stmt.span)?
                    }
                };

                if !resulting.matches_expected(existing) {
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
                Ok(())
            }
            ASTNode::If {
                branches,
                else_body,
            } => {
                for (cond, body) in branches {
                    self.require_value(cond)?;
                    let snap = self.snapshot_scope();
                    let res = self.check_block(body);
                    self.restore_scope(snap);
                    res?;
                }
                if let Some(body) = else_body {
                    let snap = self.snapshot_scope();
                    let res = self.check_block(body);
                    self.restore_scope(snap);
                    res?;
                }
                Ok(())
            }
            ASTNode::While { condition, body } => {
                self.require_value(condition)?;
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
                    let arg_type = self.require_value(arg)?;
                    if !arg_type.matches_expected(DataType::Int) {
                        return Err(CompileError::type_error(
                            format!(
                                "Invalid argument type for rangef(): expected 'int', got '{}'.",
                                arg_type.label()
                            ),
                            arg.span.or(stmt.span),
                        ));
                    }
                }

                if let Some(existing) = self.lookup_var(var_name) {
                    if existing != DataType::Int {
                        return Err(CompileError::type_error(
                            format!(
                                "Type mismatch for variable '{}': expected '{}', got 'int'.",
                                var_name, existing
                            ),
                            stmt.span,
                        ));
                    }
                }

                let snap = self.snapshot_scope();
                self.declare_var(var_name.clone(), DataType::Int);
                let res = self.check_block(body);
                self.restore_scope(snap);
                res
            }
            ASTNode::FunctionDef {
                name,
                params,
                return_type,
                contracts,
                body,
            } => {
                let sig = Self::build_signature(params, return_type.as_deref(), stmt.span)?;
                self.functions.insert(name.clone(), sig.clone());

                let prev_locals = self.locals.take();
                let prev_fn_name = self.current_fn_name.replace(name.clone());
                let prev_ret = self.current_return_type.replace(sig.return_type);

                let mut fn_locals = HashMap::new();
                for (p_name, p_type) in &sig.params {
                    fn_locals.insert(p_name.clone(), *p_type);
                }
                self.locals = Some(fn_locals);

                let contract_res = (|| -> Result<(), CompileError> {
                    for req in &contracts.requires {
                        let t = self.require_value(req)?;
                        if !t.matches_expected(DataType::Bool) {
                            return Err(CompileError::type_error(
                                format!(
                                    "requires condition must be 'bool', got '{}'.",
                                    t.label()
                                ),
                                req.span.or(stmt.span),
                            ));
                        }
                    }

                    if let Some(ret_dt) = sig.return_type {
                        if let Some(locs) = &mut self.locals {
                            locs.entry("result".to_string()).or_insert(ret_dt);
                        }
                    }
                    for ens in &contracts.ensures {
                        let t = self.require_value(ens)?;
                        if !t.matches_expected(DataType::Bool) {
                            return Err(CompileError::type_error(
                                format!(
                                    "ensures condition must be 'bool', got '{}'.",
                                    t.label()
                                ),
                                ens.span.or(stmt.span),
                            ));
                        }
                    }
                    if let Some(locs) = &mut self.locals {
                        if !sig.params.iter().any(|(p, _)| p == "result") {
                            locs.remove("result");
                        }
                    }
                    Ok(())
                })();

                let body_res = if contract_res.is_ok() {
                    self.check_block(body)
                } else {
                    Ok(())
                };

                self.locals = prev_locals;
                self.current_fn_name = prev_fn_name;
                self.current_return_type = prev_ret;

                contract_res?;
                body_res?;

                if let Some(expected_ret) = sig.return_type {
                    if !block_definitely_returns(body) {
                        return Err(CompileError::type_error(
                            format!(
                                "{}() may exit without returning a value of type '{}'.",
                                name, expected_ret
                            ),
                            stmt.span,
                        ));
                    }
                }

                Ok(())
            }
            ASTNode::Return(expr) => {
                let fn_name = self
                    .current_fn_name
                    .clone()
                    .unwrap_or_else(|| "<function>".to_string());
                match (self.current_return_type, expr) {
                    (Some(Some(expected)), Some(val_expr)) => {
                        let actual = self.require_value(val_expr)?;
                        if !actual.matches_expected(expected) {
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
                        self.require_value(val_expr)?;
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
            ASTNode::Break | ASTNode::Continue | ASTNode::Pass => Ok(()),
        }
    }

    fn require_value(&mut self, expr: &Spanned<Expression>) -> Result<ExprType, CompileError> {
        match self.check_expr(expr)? {
            Some(t) => Ok(t),
            None => {
                let fn_name = match &expr.node {
                    Expression::FunctionCall { name, .. } => name.as_str(),
                    _ => "expression",
                };
                Err(CompileError::type_error(
                    format!("Function '{}()' does not return a value.", fn_name),
                    expr.span,
                ))
            }
        }
    }

    fn check_expr(&mut self, expr: &Spanned<Expression>) -> Result<Option<ExprType>, CompileError> {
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
            Expression::Unary { op, operand } => {
                let inner = self.require_value(operand)?;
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
                let lhs = self.require_value(left)?;
                let rhs = self.require_value(right)?;
                check_binary_types(*op, lhs, rhs, right, expr.span).map(Some)
            }
            Expression::Comparison { left, comparisons } => {
                let mut current = self.require_value(left)?;
                for (op, rhs_expr) in comparisons {
                    let next = self.require_value(rhs_expr)?;
                    check_compare_types(*op, current, next, rhs_expr.span.or(expr.span))?;
                    current = next;
                }
                Ok(Some(ExprType::Exact(DataType::Bool)))
            }
            Expression::BuiltinCall { func, args } => self.check_builtin(*func, args, expr.span),
            Expression::FunctionCall { name, args } => {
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
                    let actual = self.require_value(arg_expr)?;
                    if !actual.matches_expected(*expected_type) {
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
        }
    }

    fn check_builtin(
        &mut self,
        func: BuiltinFn,
        args: &[Spanned<Expression>],
        span: Option<Span>,
    ) -> Result<Option<ExprType>, CompileError> {
        let mut arg_types = Vec::with_capacity(args.len());
        for arg in args {
            arg_types.push(self.require_value(arg)?);
        }

        let result = match func {
            BuiltinFn::Inputf | BuiltinFn::Strf => ExprType::Exact(DataType::Str),
            BuiltinFn::Typef => ExprType::Exact(DataType::Type),
            BuiltinFn::Boolf => ExprType::Exact(DataType::Bool),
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
            BuiltinFn::Absf => match arg_types[0] {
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
                        if !t.matches_expected(DataType::Int) {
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
                        arg_types[0],
                        arg_types[1],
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
            if is_numeric(l) && is_numeric(r) {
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
    }
}

fn check_compare_types(
    op: CompareOp,
    lhs: ExprType,
    rhs: ExprType,
    span: Option<Span>,
) -> Result<(), CompileError> {
    if matches!(op, CompareOp::Eq | CompareOp::Ne) {
        return Ok(());
    }

    match (lhs, rhs) {
        (ExprType::Dynamic, _) | (_, ExprType::Dynamic) => Ok(()),
        (ExprType::Exact(l), ExprType::Exact(r)) => {
            if (is_numeric(l) && is_numeric(r))
                || (l == DataType::Str && r == DataType::Str)
                || (l == DataType::Bool && r == DataType::Bool)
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
    }
}

fn is_numeric(dt: DataType) -> bool {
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
        _ => false,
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
    }
}
