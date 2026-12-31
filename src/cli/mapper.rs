use crate::compiler::domain::entities::ast::{
    ASTNode, BinaryOp, BuiltinFn, CompareOp, EnumVariantDef, Expression, FunctionContracts,
    MatchArm, MatchPattern, Parameter, Program, Spanned, StructMethod, UnaryOp,
};
use crate::runtime::domain::entities::instruction::{
    EvalExpr, Instruction, RuntimeBinaryOp, RuntimeBuiltin, RuntimeCompareOp, RuntimeContracts,
    RuntimeEnumVariant, RuntimeMatchArm, RuntimeMatchPattern, RuntimeParam, RuntimeStructMethod,
    RuntimeUnaryOp,
};

/// Maps compiled AST statements into runtime instructions across context boundaries.
pub fn program_to_instructions(program: Program) -> Vec<Instruction> {
    program
        .statements
        .into_iter()
        .map(map_statement)
        .collect()
}

fn map_statement(stmt: Spanned<ASTNode>) -> Instruction {
    let span = stmt.span;
    let instr = map_statement_node(stmt.node);
    match span {
        Some(s) => Instruction::At(s, Box::new(instr)),
        None => instr,
    }
}

fn map_statement_node(node: ASTNode) -> Instruction {
    match node {
        ASTNode::PrintStatement(expr) => Instruction::Print(map_expression(*expr)),
        ASTNode::ExpressionStatement(expr) => Instruction::Evaluate(map_expression(*expr)),
        ASTNode::Assignment {
            name,
            var_type,
            value,
        } => Instruction::Assign {
            name,
            var_type,
            value: map_expression(value),
        },
        ASTNode::Reassignment { name, op, value } => Instruction::Reassign {
            name,
            op: op.map(map_binary_op),
            value: map_expression(value),
        },
        ASTNode::IndexReassignment {
            target,
            index,
            op,
            value,
        } => Instruction::IndexReassign {
            target: map_expression(target),
            index: map_expression(index),
            op: op.map(map_binary_op),
            value: map_expression(value),
        },
        ASTNode::FieldReassignment {
            target,
            field,
            op,
            value,
        } => Instruction::FieldReassign {
            target: map_expression(target),
            field,
            op: op.map(map_binary_op),
            value: map_expression(value),
        },
        ASTNode::StructDef {
            name,
            fields,
            invariants,
            methods,
        } => {
            let mut invariant_spans = Vec::with_capacity(invariants.len());
            let mut mapped_invariants = Vec::with_capacity(invariants.len());
            for inv in invariants {
                invariant_spans.push(inv.span);
                mapped_invariants.push(map_expression(inv));
            }
            Instruction::StructDef {
                name,
                fields: fields.into_iter().map(map_param).collect(),
                invariants: mapped_invariants,
                invariant_spans,
                methods: methods.into_iter().map(map_struct_method).collect(),
            }
        }
        ASTNode::EnumDef { name, variants } => Instruction::EnumDef {
            name,
            variants: variants.into_iter().map(map_enum_variant).collect(),
        },
        ASTNode::Match { subject, arms } => Instruction::Match {
            subject: map_expression(subject),
            arms: arms.into_iter().map(map_match_arm).collect(),
        },
        ASTNode::If {
            branches,
            else_body,
        } => Instruction::If {
            branches: branches
                .into_iter()
                .map(|(cond, body)| {
                    (
                        map_expression(cond),
                        body.into_iter().map(map_statement).collect(),
                    )
                })
                .collect(),
            else_body: else_body.map(|body| body.into_iter().map(map_statement).collect()),
        },
        ASTNode::While { condition, body } => Instruction::While {
            condition: map_expression(condition),
            body: body.into_iter().map(map_statement).collect(),
        },
        ASTNode::ForRange {
            var_name,
            args,
            body,
        } => Instruction::ForRange {
            var_name,
            args: args.into_iter().map(map_expression).collect(),
            body: body.into_iter().map(map_statement).collect(),
        },
        ASTNode::ForEach {
            var_name,
            iterable,
            body,
        } => Instruction::ForEach {
            var_name,
            iterable: map_expression(iterable),
            body: body.into_iter().map(map_statement).collect(),
        },
        ASTNode::FunctionDef {
            name,
            params,
            return_type,
            contracts,
            body,
        } => Instruction::FunctionDef {
            name,
            params: params.into_iter().map(map_param).collect(),
            return_type,
            contracts: map_contracts(contracts),
            body: body.into_iter().map(map_statement).collect(),
        },
        ASTNode::Assert { condition, message } => Instruction::Assert {
            condition: map_expression(condition),
            message: message.map(map_expression),
        },
        ASTNode::Import { .. } => Instruction::Pass,
        ASTNode::Return(expr) => Instruction::Return(expr.map(map_expression)),
        ASTNode::Break => Instruction::Break,
        ASTNode::Continue => Instruction::Continue,
        ASTNode::Pass => Instruction::Pass,
    }
}

fn map_expression(expr: Spanned<Expression>) -> EvalExpr {
    match expr.node {
        Expression::Variable(name) => EvalExpr::Variable(name),
        Expression::StringLiteral(value) => EvalExpr::StringLiteral(value),
        Expression::IntLiteral(value) => EvalExpr::IntLiteral(value),
        Expression::FloatLiteral(value) => EvalExpr::FloatLiteral(value),
        Expression::BoolLiteral(value) => EvalExpr::BoolLiteral(value),
        Expression::NoneLiteral => EvalExpr::NoneLiteral,
        Expression::ListLiteral(items) => {
            EvalExpr::ListLiteral(items.into_iter().map(map_expression).collect())
        }
        Expression::DictLiteral(entries) => EvalExpr::DictLiteral(
            entries
                .into_iter()
                .map(|(k, v)| (map_expression(k), map_expression(v)))
                .collect(),
        ),
        Expression::Index { target, index } => EvalExpr::Index {
            target: Box::new(map_expression(*target)),
            index: Box::new(map_expression(*index)),
        },
        Expression::Slice {
            target,
            start,
            end,
            step,
        } => EvalExpr::Slice {
            target: Box::new(map_expression(*target)),
            start: start.map(|e| Box::new(map_expression(*e))),
            end: end.map(|e| Box::new(map_expression(*e))),
            step: step.map(|e| Box::new(map_expression(*e))),
        },
        Expression::Unary { op, operand } => EvalExpr::Unary {
            op: map_unary_op(op),
            operand: Box::new(map_expression(*operand)),
        },
        Expression::Binary { op, left, right } => EvalExpr::Binary {
            op: map_binary_op(op),
            left: Box::new(map_expression(*left)),
            right: Box::new(map_expression(*right)),
        },
        Expression::Comparison { left, comparisons } => EvalExpr::Comparison {
            left: Box::new(map_expression(*left)),
            comparisons: comparisons
                .into_iter()
                .map(|(op, rhs)| (map_compare_op(op), map_expression(rhs)))
                .collect(),
        },
        Expression::BuiltinCall { func, args } => EvalExpr::BuiltinCall {
            func: map_builtin(func),
            args: args.into_iter().map(map_expression).collect(),
        },
        Expression::FunctionCall { name, args } => EvalExpr::FunctionCall {
            name,
            args: args.into_iter().map(map_expression).collect(),
        },
        Expression::MemberAccess { object, member } => EvalExpr::MemberAccess {
            object: Box::new(map_expression(*object)),
            member,
        },
        Expression::MethodCall {
            object,
            method,
            args,
        } => EvalExpr::MethodCall {
            object: Box::new(map_expression(*object)),
            method,
            args: args.into_iter().map(map_expression).collect(),
        },
    }
}

fn map_struct_method(method: StructMethod) -> RuntimeStructMethod {
    RuntimeStructMethod {
        name: method.name,
        params: method.params.into_iter().map(map_param).collect(),
        return_type: method.return_type,
        contracts: map_contracts(method.contracts),
        body: method.body.into_iter().map(map_statement).collect(),
    }
}

fn map_enum_variant(variant: EnumVariantDef) -> RuntimeEnumVariant {
    RuntimeEnumVariant {
        name: variant.name,
        payload_types: variant.payload_types,
    }
}

fn map_match_arm(arm: MatchArm) -> RuntimeMatchArm {
    let span = arm.span;
    RuntimeMatchArm {
        pattern: match arm.pattern {
            MatchPattern::EnumVariant {
                enum_name,
                variant,
                bindings,
            } => RuntimeMatchPattern::EnumVariant {
                enum_name,
                variant,
                bindings,
            },
            MatchPattern::None => RuntimeMatchPattern::None,
            MatchPattern::Some { binding } => RuntimeMatchPattern::Some { binding },
            MatchPattern::Ok { binding } => RuntimeMatchPattern::Ok { binding },
            MatchPattern::Err { binding } => RuntimeMatchPattern::Err { binding },
            MatchPattern::BoolLiteral(b) => RuntimeMatchPattern::BoolLiteral(b),
            MatchPattern::IntLiteral(n) => RuntimeMatchPattern::IntLiteral(n),
            MatchPattern::StrLiteral(s) => RuntimeMatchPattern::StrLiteral(s),
            MatchPattern::Wildcard => RuntimeMatchPattern::Wildcard,
        },
        body: arm.body.into_iter().map(map_statement).collect(),
        span,
    }
}

fn map_param(param: Parameter) -> RuntimeParam {
    RuntimeParam {
        name: param.name,
        var_type: param.var_type,
    }
}

fn map_contracts(contracts: FunctionContracts) -> RuntimeContracts {
    let mut requires_spans = Vec::with_capacity(contracts.requires.len());
    let mut requires = Vec::with_capacity(contracts.requires.len());
    for expr in contracts.requires {
        requires_spans.push(expr.span);
        requires.push(map_expression(expr));
    }
    let mut ensures_spans = Vec::with_capacity(contracts.ensures.len());
    let mut ensures = Vec::with_capacity(contracts.ensures.len());
    for expr in contracts.ensures {
        ensures_spans.push(expr.span);
        ensures.push(map_expression(expr));
    }
    RuntimeContracts {
        requires,
        requires_spans,
        ensures,
        ensures_spans,
    }
}

fn map_unary_op(op: UnaryOp) -> RuntimeUnaryOp {
    match op {
        UnaryOp::Plus => RuntimeUnaryOp::Plus,
        UnaryOp::Minus => RuntimeUnaryOp::Minus,
        UnaryOp::Not => RuntimeUnaryOp::Not,
    }
}

fn map_binary_op(op: BinaryOp) -> RuntimeBinaryOp {
    match op {
        BinaryOp::Add => RuntimeBinaryOp::Add,
        BinaryOp::Sub => RuntimeBinaryOp::Sub,
        BinaryOp::Mul => RuntimeBinaryOp::Mul,
        BinaryOp::Div => RuntimeBinaryOp::Div,
        BinaryOp::FloorDiv => RuntimeBinaryOp::FloorDiv,
        BinaryOp::Mod => RuntimeBinaryOp::Mod,
        BinaryOp::Pow => RuntimeBinaryOp::Pow,
        BinaryOp::And => RuntimeBinaryOp::And,
        BinaryOp::Or => RuntimeBinaryOp::Or,
    }
}

fn map_compare_op(op: CompareOp) -> RuntimeCompareOp {
    match op {
        CompareOp::Eq => RuntimeCompareOp::Eq,
        CompareOp::Ne => RuntimeCompareOp::Ne,
        CompareOp::Lt => RuntimeCompareOp::Lt,
        CompareOp::Le => RuntimeCompareOp::Le,
        CompareOp::Gt => RuntimeCompareOp::Gt,
        CompareOp::Ge => RuntimeCompareOp::Ge,
        CompareOp::In => RuntimeCompareOp::In,
        CompareOp::NotIn => RuntimeCompareOp::NotIn,
    }
}

fn map_builtin(func: BuiltinFn) -> RuntimeBuiltin {
    match func {
        BuiltinFn::Inputf => RuntimeBuiltin::Inputf,
        BuiltinFn::Typef => RuntimeBuiltin::Typef,
        BuiltinFn::Intf => RuntimeBuiltin::Intf,
        BuiltinFn::Floatf => RuntimeBuiltin::Floatf,
        BuiltinFn::Strf => RuntimeBuiltin::Strf,
        BuiltinFn::Boolf => RuntimeBuiltin::Boolf,
        BuiltinFn::Absf => RuntimeBuiltin::Absf,
        BuiltinFn::Powf => RuntimeBuiltin::Powf,
        BuiltinFn::Minf => RuntimeBuiltin::Minf,
        BuiltinFn::Maxf => RuntimeBuiltin::Maxf,
        BuiltinFn::Lenf => RuntimeBuiltin::Lenf,
        BuiltinFn::Appendf => RuntimeBuiltin::Appendf,
        BuiltinFn::Popf => RuntimeBuiltin::Popf,
        BuiltinFn::Sortf => RuntimeBuiltin::Sortf,
        BuiltinFn::Splitf => RuntimeBuiltin::Splitf,
        BuiltinFn::Joinf => RuntimeBuiltin::Joinf,
        BuiltinFn::Trimf => RuntimeBuiltin::Trimf,
        BuiltinFn::Keysf => RuntimeBuiltin::Keysf,
        BuiltinFn::Valuesf => RuntimeBuiltin::Valuesf,
        BuiltinFn::Getf => RuntimeBuiltin::Getf,
        BuiltinFn::Unwrapf => RuntimeBuiltin::Unwrapf,
        BuiltinFn::Formatf => RuntimeBuiltin::Formatf,
        BuiltinFn::Replacef => RuntimeBuiltin::Replacef,
        BuiltinFn::Upperf => RuntimeBuiltin::Upperf,
        BuiltinFn::Lowerf => RuntimeBuiltin::Lowerf,
        BuiltinFn::Argsf => RuntimeBuiltin::Argsf,
        BuiltinFn::Envf => RuntimeBuiltin::Envf,
        BuiltinFn::Existsf => RuntimeBuiltin::Existsf,
        BuiltinFn::Readf => RuntimeBuiltin::Readf,
        BuiltinFn::Writef => RuntimeBuiltin::Writef,
        BuiltinFn::Ok => RuntimeBuiltin::Ok,
        BuiltinFn::Err => RuntimeBuiltin::Err,
        BuiltinFn::IsOkf => RuntimeBuiltin::IsOkf,
        BuiltinFn::IsErrf => RuntimeBuiltin::IsErrf,
        BuiltinFn::UnwrapOkf => RuntimeBuiltin::UnwrapOkf,
        BuiltinFn::UnwrapErrf => RuntimeBuiltin::UnwrapErrf,
        BuiltinFn::TryReadf => RuntimeBuiltin::TryReadf,
        BuiltinFn::TryIntf => RuntimeBuiltin::TryIntf,
    }
}
