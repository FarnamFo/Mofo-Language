use crate::shared::errors::SourceSpan;

/// Unary operators evaluated at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeUnaryOp {
    Plus,
    Minus,
    Not,
}

/// Binary operators evaluated at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    And,
    Or,
}

/// Comparison operators evaluated at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeCompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
}

/// Built-in value-returning functions evaluated at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeBuiltin {
    Inputf,
    Typef,
    Intf,
    Floatf,
    Strf,
    Boolf,
    Absf,
    Powf,
    Minf,
    Maxf,
    Lenf,
    Appendf,
    Popf,
    Sortf,
    Splitf,
    Joinf,
    Trimf,
    Keysf,
    Valuesf,
    Getf,
    Unwrapf,
    Formatf,
    Replacef,
    Upperf,
    Lowerf,
    Argsf,
    Envf,
    Existsf,
    Readf,
    Writef,
    Ok,
    Err,
    IsOkf,
    IsErrf,
    UnwrapOkf,
    UnwrapErrf,
    TryReadf,
    TryIntf,
}

/// Typed parameter in a runtime function definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeParam {
    pub name: String,
    pub var_type: String,
}

/// Precondition (`requires`) and postcondition (`ensures`) contracts on a runtime function.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeContracts {
    pub requires: Vec<EvalExpr>,
    pub requires_spans: Vec<Option<SourceSpan>>,
    pub ensures: Vec<EvalExpr>,
    pub ensures_spans: Vec<Option<SourceSpan>>,
}

/// Typed method stored on a runtime `StructRecord`.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeStructMethod {
    pub name: String,
    pub params: Vec<RuntimeParam>,
    pub return_type: Option<String>,
    pub contracts: RuntimeContracts,
    pub body: Vec<Instruction>,
}

/// Variant declaration inside a runtime `EnumRecord`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeEnumVariant {
    pub name: String,
    pub payload_types: Vec<String>,
}

/// Pattern matched by a `case` arm at runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeMatchPattern {
    EnumVariant {
        enum_name: String,
        variant: String,
        bindings: Vec<String>,
    },
    None,
    Some {
        binding: String,
    },
    Ok {
        binding: String,
    },
    Err {
        binding: String,
    },
    BoolLiteral(bool),
    IntLiteral(i64),
    StrLiteral(String),
    Wildcard,
}

/// Runtime `case` arm inside `Instruction::Match`.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeMatchArm {
    pub pattern: RuntimeMatchPattern,
    pub body: Vec<Instruction>,
    pub span: Option<SourceSpan>,
}

/// Executable runtime instructions decoupled from compiler AST types.
#[derive(Debug, Clone, PartialEq)]
pub enum Instruction {
    At(SourceSpan, Box<Instruction>),
    Print(EvalExpr),
    Evaluate(EvalExpr),
    Assign {
        name: String,
        var_type: String,
        value: EvalExpr,
    },
    Reassign {
        name: String,
        op: Option<RuntimeBinaryOp>,
        value: EvalExpr,
    },
    IndexReassign {
        target: EvalExpr,
        index: EvalExpr,
        op: Option<RuntimeBinaryOp>,
        value: EvalExpr,
    },
    FieldReassign {
        target: EvalExpr,
        field: String,
        op: Option<RuntimeBinaryOp>,
        value: EvalExpr,
    },
    StructDef {
        name: String,
        fields: Vec<RuntimeParam>,
        invariants: Vec<EvalExpr>,
        invariant_spans: Vec<Option<SourceSpan>>,
        methods: Vec<RuntimeStructMethod>,
    },
    EnumDef {
        name: String,
        variants: Vec<RuntimeEnumVariant>,
    },
    Match {
        subject: EvalExpr,
        arms: Vec<RuntimeMatchArm>,
    },
    If {
        branches: Vec<(EvalExpr, Vec<Instruction>)>,
        else_body: Option<Vec<Instruction>>,
    },
    While {
        condition: EvalExpr,
        body: Vec<Instruction>,
    },
    ForRange {
        var_name: String,
        args: Vec<EvalExpr>,
        body: Vec<Instruction>,
    },
    ForEach {
        var_name: String,
        iterable: EvalExpr,
        body: Vec<Instruction>,
    },
    FunctionDef {
        name: String,
        params: Vec<RuntimeParam>,
        return_type: Option<String>,
        contracts: RuntimeContracts,
        body: Vec<Instruction>,
    },
    Assert {
        condition: EvalExpr,
        message: Option<EvalExpr>,
    },
    Return(Option<EvalExpr>),
    Break,
    Continue,
    Pass,
}

/// Expressions evaluated at runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum EvalExpr {
    Variable(String),
    StringLiteral(String),
    IntLiteral(i64),
    FloatLiteral(f64),
    BoolLiteral(bool),
    NoneLiteral,
    ListLiteral(Vec<EvalExpr>),
    DictLiteral(Vec<(EvalExpr, EvalExpr)>),
    Index {
        target: Box<EvalExpr>,
        index: Box<EvalExpr>,
    },
    Slice {
        target: Box<EvalExpr>,
        start: Option<Box<EvalExpr>>,
        end: Option<Box<EvalExpr>>,
        step: Option<Box<EvalExpr>>,
    },
    Unary {
        op: RuntimeUnaryOp,
        operand: Box<EvalExpr>,
    },
    Binary {
        op: RuntimeBinaryOp,
        left: Box<EvalExpr>,
        right: Box<EvalExpr>,
    },
    Comparison {
        left: Box<EvalExpr>,
        comparisons: Vec<(RuntimeCompareOp, EvalExpr)>,
    },
    BuiltinCall {
        func: RuntimeBuiltin,
        args: Vec<EvalExpr>,
    },
    FunctionCall {
        name: String,
        args: Vec<EvalExpr>,
    },
    MemberAccess {
        object: Box<EvalExpr>,
        member: String,
    },
    MethodCall {
        object: Box<EvalExpr>,
        method: String,
        args: Vec<EvalExpr>,
    },
}
