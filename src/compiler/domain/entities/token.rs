/// 1-based source location for a token or diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
}

impl Span {
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// Token paired with its starting source location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpannedToken {
    pub token: Token,
    pub span: Span,
}

/// Lexical tokens emitted by the Mofo lexer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    KeywordPrintf,
    KeywordAnd,
    KeywordOr,
    KeywordNot,
    KeywordIf,
    KeywordElif,
    KeywordElse,
    KeywordWhile,
    KeywordFor,
    KeywordIn,
    KeywordBreak,
    KeywordContinue,
    KeywordPass,
    KeywordDef,
    KeywordStruct,
    KeywordEnum,
    KeywordMatch,
    KeywordCase,
    KeywordReturn,
    KeywordRequires,
    KeywordEnsures,
    KeywordAssertf,
    KeywordImport,
    KeywordFrom,
    KeywordAs,
    Identifier(String),
    StringLiteral(String),
    IntLiteral(String),
    FloatLiteral(String),
    BoolLiteral(bool),
    NoneLiteral,
    Type(String),
    Colon,
    Comma,
    Dot,
    Arrow,
    ParenOpen,
    ParenClose,
    BracketOpen,
    BracketClose,
    BraceOpen,
    BraceClose,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    DoubleStarAssign,
    SlashAssign,
    DoubleSlashAssign,
    PercentAssign,
    EqualEqual,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Plus,
    Minus,
    Star,
    DoubleStar,
    Slash,
    DoubleSlash,
    Percent,
    Newline,
    Indent,
    Dedent,
    Eof,
}
