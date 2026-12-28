use crate::compiler::domain::entities::token::Span;

/// AST node paired with its starting source location.
#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Option<Span>,
}

impl<T> Spanned<T> {
    pub fn new(node: T, span: Option<Span>) -> Self {
        Self { node, span }
    }
}

/// Unary operators supported in expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
}

/// Binary operators supported in expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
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

/// Comparison operators (supports Python-style chaining).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
}

/// Built-in value-returning functions in Mofo Language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinFn {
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

impl BuiltinFn {
    /// Resolves a built-in function name, if recognized.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "inputf" => Some(Self::Inputf),
            "typef" => Some(Self::Typef),
            "intf" => Some(Self::Intf),
            "floatf" => Some(Self::Floatf),
            "strf" => Some(Self::Strf),
            "boolf" => Some(Self::Boolf),
            "absf" => Some(Self::Absf),
            "powf" => Some(Self::Powf),
            "minf" => Some(Self::Minf),
            "maxf" => Some(Self::Maxf),
            "lenf" => Some(Self::Lenf),
            "appendf" => Some(Self::Appendf),
            "popf" => Some(Self::Popf),
            "sortf" => Some(Self::Sortf),
            "splitf" => Some(Self::Splitf),
            "joinf" => Some(Self::Joinf),
            "trimf" => Some(Self::Trimf),
            "keysf" => Some(Self::Keysf),
            "valuesf" => Some(Self::Valuesf),
            "getf" => Some(Self::Getf),
            "unwrapf" => Some(Self::Unwrapf),
            "formatf" => Some(Self::Formatf),
            "replacef" => Some(Self::Replacef),
            "upperf" => Some(Self::Upperf),
            "lowerf" => Some(Self::Lowerf),
            "argsf" => Some(Self::Argsf),
            "envf" => Some(Self::Envf),
            "existsf" => Some(Self::Existsf),
            "readf" => Some(Self::Readf),
            "writef" => Some(Self::Writef),
            "Ok" => Some(Self::Ok),
            "Err" => Some(Self::Err),
            "is_okf" => Some(Self::IsOkf),
            "is_errf" => Some(Self::IsErrf),
            "unwrap_okf" => Some(Self::UnwrapOkf),
            "unwrap_errf" => Some(Self::UnwrapErrf),
            "try_readf" => Some(Self::TryReadf),
            "try_intf" => Some(Self::TryIntf),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Inputf => "inputf",
            Self::Typef => "typef",
            Self::Intf => "intf",
            Self::Floatf => "floatf",
            Self::Strf => "strf",
            Self::Boolf => "boolf",
            Self::Absf => "absf",
            Self::Powf => "powf",
            Self::Minf => "minf",
            Self::Maxf => "maxf",
            Self::Lenf => "lenf",
            Self::Appendf => "appendf",
            Self::Popf => "popf",
            Self::Sortf => "sortf",
            Self::Splitf => "splitf",
            Self::Joinf => "joinf",
            Self::Trimf => "trimf",
            Self::Keysf => "keysf",
            Self::Valuesf => "valuesf",
            Self::Getf => "getf",
            Self::Unwrapf => "unwrapf",
            Self::Formatf => "formatf",
            Self::Replacef => "replacef",
            Self::Upperf => "upperf",
            Self::Lowerf => "lowerf",
            Self::Argsf => "argsf",
            Self::Envf => "envf",
            Self::Existsf => "existsf",
            Self::Readf => "readf",
            Self::Writef => "writef",
            Self::Ok => "Ok",
            Self::Err => "Err",
            Self::IsOkf => "is_okf",
            Self::IsErrf => "is_errf",
            Self::UnwrapOkf => "unwrap_okf",
            Self::UnwrapErrf => "unwrap_errf",
            Self::TryReadf => "try_readf",
            Self::TryIntf => "try_intf",
        }
    }
}

/// Typed parameter in a function definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub var_type: String,
}

/// Precondition (`requires`) and postcondition (`ensures`) contracts on a function.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionContracts {
    pub requires: Vec<Spanned<Expression>>,
    pub ensures: Vec<Spanned<Expression>>,
}

/// Typed method declared inside a `struct` block.
#[derive(Debug, Clone, PartialEq)]
pub struct StructMethod {
    pub name: String,
    pub params: Vec<Parameter>,
    pub return_type: Option<String>,
    pub contracts: FunctionContracts,
    pub body: Vec<Spanned<ASTNode>>,
}

/// Variant declaration inside an `enum` block (unit or positional payload).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumVariantDef {
    pub name: String,
    pub payload_types: Vec<String>,
}

/// Pattern matched by a `case` arm in a `match` statement.
#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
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

/// Single `case Pattern:` arm inside a `match` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    pub body: Vec<Spanned<ASTNode>>,
    pub span: Option<Span>,
}

/// Top-level and block AST statements produced by the parser.
#[derive(Debug, Clone, PartialEq)]
pub enum ASTNode {
    PrintStatement(Box<Spanned<Expression>>),
    ExpressionStatement(Box<Spanned<Expression>>),
    Assignment {
        name: String,
        var_type: String,
        value: Spanned<Expression>,
    },
    Reassignment {
        name: String,
        op: Option<BinaryOp>,
        value: Spanned<Expression>,
    },
    IndexReassignment {
        target: Spanned<Expression>,
        index: Spanned<Expression>,
        op: Option<BinaryOp>,
        value: Spanned<Expression>,
    },
    FieldReassignment {
        target: Spanned<Expression>,
        field: String,
        op: Option<BinaryOp>,
        value: Spanned<Expression>,
    },
    StructDef {
        name: String,
        fields: Vec<Parameter>,
        invariants: Vec<Spanned<Expression>>,
        methods: Vec<StructMethod>,
    },
    EnumDef {
        name: String,
        variants: Vec<EnumVariantDef>,
    },
    Match {
        subject: Spanned<Expression>,
        arms: Vec<MatchArm>,
    },
    If {
        branches: Vec<(Spanned<Expression>, Vec<Spanned<ASTNode>>)>,
        else_body: Option<Vec<Spanned<ASTNode>>>,
    },
    While {
        condition: Spanned<Expression>,
        body: Vec<Spanned<ASTNode>>,
    },
    ForRange {
        var_name: String,
        args: Vec<Spanned<Expression>>,
        body: Vec<Spanned<ASTNode>>,
    },
    ForEach {
        var_name: String,
        iterable: Spanned<Expression>,
        body: Vec<Spanned<ASTNode>>,
    },
    FunctionDef {
        name: String,
        params: Vec<Parameter>,
        return_type: Option<String>,
        contracts: FunctionContracts,
        body: Vec<Spanned<ASTNode>>,
    },
    Assert {
        condition: Spanned<Expression>,
        message: Option<Spanned<Expression>>,
    },
    Import {
        module_path: Vec<String>,
        alias: Option<String>,
        names: Option<Vec<(String, Option<String>)>>,
    },
    Return(Option<Spanned<Expression>>),
    Break,
    Continue,
    Pass,
}

/// Expressions evaluated within statements.
#[derive(Debug, Clone, PartialEq)]
pub enum Expression {
    Variable(String),
    StringLiteral(String),
    IntLiteral(i64),
    FloatLiteral(f64),
    BoolLiteral(bool),
    NoneLiteral,
    ListLiteral(Vec<Spanned<Expression>>),
    DictLiteral(Vec<(Spanned<Expression>, Spanned<Expression>)>),
    Index {
        target: Box<Spanned<Expression>>,
        index: Box<Spanned<Expression>>,
    },
    Slice {
        target: Box<Spanned<Expression>>,
        start: Option<Box<Spanned<Expression>>>,
        end: Option<Box<Spanned<Expression>>>,
        step: Option<Box<Spanned<Expression>>>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Spanned<Expression>>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Spanned<Expression>>,
        right: Box<Spanned<Expression>>,
    },
    Comparison {
        left: Box<Spanned<Expression>>,
        comparisons: Vec<(CompareOp, Spanned<Expression>)>,
    },
    BuiltinCall {
        func: BuiltinFn,
        args: Vec<Spanned<Expression>>,
    },
    FunctionCall {
        name: String,
        args: Vec<Spanned<Expression>>,
    },
    MemberAccess {
        object: Box<Spanned<Expression>>,
        member: String,
    },
    MethodCall {
        object: Box<Spanned<Expression>>,
        method: String,
        args: Vec<Spanned<Expression>>,
    },
}

/// Parsed program unit containing ordered statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub statements: Vec<Spanned<ASTNode>>,
}
