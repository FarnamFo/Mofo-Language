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
    Identifier(String),
    StringLiteral(String),
    IntLiteral(String),
    Type(String),
    Colon,
    Comma,
    ParenOpen,
    ParenClose,
    Assign,
    Plus,
    Minus,
    Star,
    DoubleStar,
    Slash,
    DoubleSlash,
    Percent,
    Eof,
}
