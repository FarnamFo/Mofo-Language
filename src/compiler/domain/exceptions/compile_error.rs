use std::fmt;

use crate::compiler::domain::entities::token::Span;

/// Domain errors raised during source loading, lexing, parsing, or static type checking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    SourceRead(String),
    UnexpectedCharacter {
        ch: char,
        line: usize,
        column: usize,
    },
    UnterminatedString {
        line: usize,
        column: usize,
    },
    InvalidEscape {
        ch: char,
        line: usize,
        column: usize,
    },
    IndentationError {
        message: String,
        line: usize,
        column: usize,
    },
    ParseError {
        message: String,
        span: Option<Span>,
    },
    TypeError {
        message: String,
        span: Option<Span>,
    },
}

impl CompileError {
    /// Constructs a `ParseError` with an optional source span.
    pub fn parse(message: impl Into<String>, span: Option<Span>) -> Self {
        Self::ParseError {
            message: message.into(),
            span,
        }
    }

    /// Constructs a `TypeError` with an optional source span.
    pub fn type_error(message: impl Into<String>, span: Option<Span>) -> Self {
        Self::TypeError {
            message: message.into(),
            span,
        }
    }

    /// Returns `(stage, error_type, span, raw_message)` for structured diagnostics.
    pub fn diagnostic(&self) -> (&'static str, &'static str, Option<Span>, String) {
        match self {
            Self::SourceRead(msg) => ("io", "SourceReadError", None, msg.clone()),
            Self::UnexpectedCharacter { ch, line, column } => (
                "lex",
                "UnexpectedCharacter",
                Some(Span::new(*line, *column)),
                format!("Unexpected character '{}'.", ch),
            ),
            Self::UnterminatedString { line, column } => (
                "lex",
                "UnterminatedString",
                Some(Span::new(*line, *column)),
                "Unterminated string literal.".to_string(),
            ),
            Self::InvalidEscape { ch, line, column } => (
                "lex",
                "InvalidEscape",
                Some(Span::new(*line, *column)),
                format!("Invalid escape sequence '\\{}'.", ch),
            ),
            Self::IndentationError {
                message,
                line,
                column,
            } => (
                "lex",
                "IndentationError",
                Some(Span::new(*line, *column)),
                message.clone(),
            ),
            Self::ParseError { message, span } => ("parse", "ParseError", *span, message.clone()),
            Self::TypeError { message, span } => {
                ("typecheck", "TypeError", *span, message.clone())
            }
        }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceRead(msg) => write!(f, "Error reading file: {}", msg),
            Self::UnexpectedCharacter { ch, line, column } => {
                write!(
                    f,
                    "Lexing Error at {}:{}: Unexpected character '{}'.",
                    line, column, ch
                )
            }
            Self::UnterminatedString { line, column } => {
                write!(
                    f,
                    "Lexing Error at {}:{}: Unterminated string literal.",
                    line, column
                )
            }
            Self::InvalidEscape { ch, line, column } => {
                write!(
                    f,
                    "Lexing Error at {}:{}: Invalid escape sequence '\\{}'.",
                    line, column, ch
                )
            }
            Self::IndentationError {
                message,
                line,
                column,
            } => write!(f, "Indentation Error at {}:{}: {}", line, column, message),
            Self::ParseError {
                message,
                span: Some(span),
            } => write!(
                f,
                "Parsing Error at {}:{}: {}",
                span.line, span.column, message
            ),
            Self::ParseError {
                message,
                span: None,
            } => write!(f, "Parsing Error: {}", message),
            Self::TypeError {
                message,
                span: Some(span),
            } => write!(
                f,
                "Type Error at {}:{}: {}",
                span.line, span.column, message
            ),
            Self::TypeError {
                message,
                span: None,
            } => write!(f, "Type Error: {}", message),
        }
    }
}

impl std::error::Error for CompileError {}
