use std::str::FromStr;

use crate::compiler::domain::entities::token::{Span, SpannedToken, Token};
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::shared::enums::DataType;

/// Pure lexical analysis service converting source text into tokens.
#[derive(Debug, Default, Clone, Copy)]
pub struct LexerService;

impl LexerService {
    pub fn new() -> Self {
        Self
    }

    /// Tokenizes the entire source string into `SpannedToken`s, ending with `Token::Eof`.
    pub fn tokenize_spanned(&self, input: &str) -> Result<Vec<SpannedToken>, CompileError> {
        let mut cursor = LexCursor::new(input);
        let mut tokens = Vec::new();

        loop {
            let spanned = cursor.next_token()?;
            let is_eof = spanned.token == Token::Eof;
            tokens.push(spanned);
            if is_eof {
                break;
            }
        }

        Ok(tokens)
    }

    /// Tokenizes the entire source string into bare `Token`s, ending with `Token::Eof`.
    pub fn tokenize(&self, input: &str) -> Result<Vec<Token>, CompileError> {
        Ok(self
            .tokenize_spanned(input)?
            .into_iter()
            .map(|st| st.token)
            .collect())
    }
}

struct LexCursor<'a> {
    input: &'a str,
    position: usize, // Always a valid UTF-8 byte boundary
    line: usize,
    column: usize,
}

impl<'a> LexCursor<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            position: 0,
            line: 1,
            column: 1,
        }
    }

    fn current_span(&self) -> Span {
        Span::new(self.line, self.column)
    }

    fn peek_char(&self) -> Option<char> {
        self.input[self.position..].chars().next()
    }

    fn advance(&mut self, ch: char) {
        self.position += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
    }

    fn consume_if(&mut self, expected: char) -> bool {
        if self.peek_char() == Some(expected) {
            self.advance(expected);
            true
        } else {
            false
        }
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            while let Some(ch) = self.peek_char() {
                if ch.is_whitespace() {
                    self.advance(ch);
                } else {
                    break;
                }
            }

            if self.peek_char() == Some('#') {
                while let Some(ch) = self.peek_char() {
                    if ch == '\n' {
                        break;
                    }
                    self.advance(ch);
                }
                continue;
            }

            break;
        }
    }

    fn next_token(&mut self) -> Result<SpannedToken, CompileError> {
        self.skip_whitespace_and_comments();

        let span = self.current_span();
        let Some(ch) = self.peek_char() else {
            return Ok(SpannedToken {
                token: Token::Eof,
                span,
            });
        };

        let token = match ch {
            ':' => {
                self.advance(ch);
                Token::Colon
            }
            ',' => {
                self.advance(ch);
                Token::Comma
            }
            '(' => {
                self.advance(ch);
                Token::ParenOpen
            }
            ')' => {
                self.advance(ch);
                Token::ParenClose
            }
            '+' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::PlusAssign
                } else {
                    Token::Plus
                }
            }
            '-' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::MinusAssign
                } else {
                    Token::Minus
                }
            }
            '%' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::PercentAssign
                } else {
                    Token::Percent
                }
            }
            '=' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::EqualEqual
                } else {
                    Token::Assign
                }
            }
            '!' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::NotEqual
                } else {
                    return Err(CompileError::UnexpectedCharacter {
                        ch: '!',
                        line: span.line,
                        column: span.column,
                    });
                }
            }
            '<' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::LessEqual
                } else {
                    Token::Less
                }
            }
            '>' => {
                self.advance(ch);
                if self.consume_if('=') {
                    Token::GreaterEqual
                } else {
                    Token::Greater
                }
            }
            '*' => {
                self.advance(ch);
                if self.consume_if('*') {
                    if self.consume_if('=') {
                        Token::DoubleStarAssign
                    } else {
                        Token::DoubleStar
                    }
                } else if self.consume_if('=') {
                    Token::StarAssign
                } else {
                    Token::Star
                }
            }
            '/' => {
                self.advance(ch);
                if self.consume_if('/') {
                    if self.consume_if('=') {
                        Token::DoubleSlashAssign
                    } else {
                        Token::DoubleSlash
                    }
                } else if self.consume_if('=') {
                    Token::SlashAssign
                } else {
                    Token::Slash
                }
            }
            '"' => return self.read_string(span),
            '0'..='9' => return self.read_number(span),
            'a'..='z' | 'A'..='Z' | '_' => return Ok(self.read_identifier_or_keyword(span)),
            other => {
                return Err(CompileError::UnexpectedCharacter {
                    ch: other,
                    line: span.line,
                    column: span.column,
                });
            }
        };

        Ok(SpannedToken { token, span })
    }

    fn read_string(&mut self, start_span: Span) -> Result<SpannedToken, CompileError> {
        self.advance('"');
        let start = self.position;

        while let Some(ch) = self.peek_char() {
            if ch == '"' {
                let literal = self.input[start..self.position].to_string();
                self.advance(ch);
                return Ok(SpannedToken {
                    token: Token::StringLiteral(literal),
                    span: start_span,
                });
            }
            self.advance(ch);
        }

        Err(CompileError::UnterminatedString {
            line: start_span.line,
            column: start_span.column,
        })
    }

    fn read_number(&mut self, start_span: Span) -> Result<SpannedToken, CompileError> {
        let start = self.position;

        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() {
                self.advance(ch);
            } else {
                break;
            }
        }

        if let Some(ch) = self.peek_char() {
            if ch.is_alphabetic() || ch == '_' {
                let err_span = self.current_span();
                return Err(CompileError::UnexpectedCharacter {
                    ch,
                    line: err_span.line,
                    column: err_span.column,
                });
            }
        }

        Ok(SpannedToken {
            token: Token::IntLiteral(self.input[start..self.position].to_string()),
            span: start_span,
        })
    }

    fn read_identifier_or_keyword(&mut self, start_span: Span) -> SpannedToken {
        let start = self.position;

        while let Some(ch) = self.peek_char() {
            if ch.is_alphanumeric() || ch == '_' {
                self.advance(ch);
            } else {
                break;
            }
        }

        let word = &self.input[start..self.position];
        let token = match word {
            "printf" => Token::KeywordPrintf,
            "and" => Token::KeywordAnd,
            "or" => Token::KeywordOr,
            "not" => Token::KeywordNot,
            "True" => Token::BoolLiteral(true),
            "False" => Token::BoolLiteral(false),
            _ if DataType::from_str(word).is_ok() => Token::Type(word.to_string()),
            _ => Token::Identifier(word.to_string()),
        };

        SpannedToken {
            token,
            span: start_span,
        }
    }
}
