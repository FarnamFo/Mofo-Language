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
        }
    }
}

/// Typed parameter in a function definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub var_type: String,
}

/// Top-level and block AST statements produced by the parser.
#[derive(Debug, Clone, PartialEq)]
pub enum ASTNode {
    PrintStatement(Box<Expression>),
    ExpressionStatement(Box<Expression>),
    Assignment {
        name: String,
        var_type: String,
        value: Expression,
    },
    Reassignment {
        name: String,
        op: Option<BinaryOp>,
        value: Expression,
    },
    If {
        branches: Vec<(Expression, Vec<ASTNode>)>,
        else_body: Option<Vec<ASTNode>>,
    },
    While {
        condition: Expression,
        body: Vec<ASTNode>,
    },
    ForRange {
        var_name: String,
        args: Vec<Expression>,
        body: Vec<ASTNode>,
    },
    FunctionDef {
        name: String,
        params: Vec<Parameter>,
        return_type: Option<String>,
        body: Vec<ASTNode>,
    },
    Return(Option<Expression>),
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
    Unary {
        op: UnaryOp,
        operand: Box<Expression>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    Comparison {
        left: Box<Expression>,
        comparisons: Vec<(CompareOp, Expression)>,
    },
    BuiltinCall {
        func: BuiltinFn,
        args: Vec<Expression>,
    },
    FunctionCall {
        name: String,
        args: Vec<Expression>,
    },
}

/// Parsed program unit containing ordered statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub statements: Vec<ASTNode>,
}
