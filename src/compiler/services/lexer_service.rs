use std::collections::VecDeque;
use std::str::FromStr;

use crate::compiler::domain::entities::token::{Span, SpannedToken, Token};
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::shared::enums::DataType;

/// Pure lexical analysis service converting source text into tokens with Python-style indentation.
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
    indent_stack: Vec<usize>,
    pending: VecDeque<SpannedToken>,
    at_line_start: bool,
    paren_depth: usize,
}

impl<'a> LexCursor<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            position: 0,
            line: 1,
            column: 1,
            indent_stack: vec![0],
            pending: VecDeque::new(),
            at_line_start: true,
            paren_depth: 0,
        }
    }

    fn current_span(&self) -> Span {
        Span::new(self.line, self.column)
    }

    fn peek_char(&self) -> Option<char> {
        self.input[self.position..].chars().next()
    }

    fn peek_nth_char(&self, n: usize) -> Option<char> {
        self.input[self.position..].chars().nth(n)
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

    fn skip_to_eol(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch == '\n' {
                break;
            }
            self.advance(ch);
        }
    }

    fn handle_line_start(&mut self) -> Result<Option<SpannedToken>, CompileError> {
        loop {
            let mut spaces = 0usize;
            while let Some(ch) = self.peek_char() {
                match ch {
                    ' ' => {
                        spaces += 1;
                        self.advance(ch);
                    }
                    '\t' => {
                        return Err(CompileError::IndentationError {
                            message: "Tabs are not allowed for indentation; use spaces."
                                .to_string(),
                            line: self.line,
                            column: self.column,
                        });
                    }
                    _ => break,
                }
            }

            match self.peek_char() {
                Some('\r') => {
                    self.advance('\r');
                    if self.peek_char() == Some('\n') {
                        self.advance('\n');
                    }
                    continue;
                }
                Some('\n') => {
                    self.advance('\n');
                    continue;
                }
                Some('#') => {
                    self.skip_to_eol();
                    if self.peek_char() == Some('\n') {
                        self.advance('\n');
                        continue;
                    }
                    // EOF after comment
                    return Ok(Some(self.emit_eof()));
                }
                None => {
                    return Ok(Some(self.emit_eof()));
                }
                Some(_) => {
                    self.at_line_start = false;
                    let span = self.current_span();
                    let top = *self.indent_stack.last().expect("indent stack non-empty");
                    if spaces > top {
                        self.indent_stack.push(spaces);
                        return Ok(Some(SpannedToken {
                            token: Token::Indent,
                            span,
                        }));
                    } else if spaces < top {
                        while let Some(&level) = self.indent_stack.last() {
                            if level > spaces {
                                self.indent_stack.pop();
                                self.pending.push_back(SpannedToken {
                                    token: Token::Dedent,
                                    span,
                                });
                            } else {
                                break;
                            }
                        }
                        if *self.indent_stack.last().expect("indent stack non-empty") != spaces {
                            return Err(CompileError::IndentationError {
                                message: "Unindent does not match any outer indentation level."
                                    .to_string(),
                                line: span.line,
                                column: span.column,
                            });
                        }
                        return Ok(self.pending.pop_front());
                    }
                    return Ok(None);
                }
            }
        }
    }

    fn emit_eof(&mut self) -> SpannedToken {
        let span = self.current_span();
        while self.indent_stack.len() > 1 {
            self.indent_stack.pop();
            self.pending.push_back(SpannedToken {
                token: Token::Dedent,
                span,
            });
        }
        self.pending.push_back(SpannedToken {
            token: Token::Eof,
            span,
        });
        self.pending.pop_front().expect("eof queued")
    }

    fn skip_inline_whitespace(&mut self) {
        loop {
            while let Some(ch) = self.peek_char() {
                if ch == ' ' || ch == '\t' || ch == '\r' {
                    self.advance(ch);
                } else {
                    break;
                }
            }
            if self.peek_char() == Some('#') {
                self.skip_to_eol();
                continue;
            }
            break;
        }
    }

    fn next_token(&mut self) -> Result<SpannedToken, CompileError> {
        if let Some(tok) = self.pending.pop_front() {
            return Ok(tok);
        }

        if self.at_line_start && self.paren_depth == 0 {
            if let Some(tok) = self.handle_line_start()? {
                return Ok(tok);
            }
        }

        loop {
            self.skip_inline_whitespace();

            let span = self.current_span();
            let Some(ch) = self.peek_char() else {
                return Ok(self.emit_eof());
            };

            if ch == '\n' {
                self.advance(ch);
                if self.paren_depth == 0 {
                    self.at_line_start = true;
                    return Ok(SpannedToken {
                        token: Token::Newline,
                        span,
                    });
                }
                continue;
            }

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
                    self.paren_depth += 1;
                    Token::ParenOpen
                }
                ')' => {
                    self.advance(ch);
                    self.paren_depth = self.paren_depth.saturating_sub(1);
                    Token::ParenClose
                }
                '[' => {
                    self.advance(ch);
                    self.paren_depth += 1;
                    Token::BracketOpen
                }
                ']' => {
                    self.advance(ch);
                    self.paren_depth = self.paren_depth.saturating_sub(1);
                    Token::BracketClose
                }
                '{' => {
                    self.advance(ch);
                    self.paren_depth += 1;
                    Token::BraceOpen
                }
                '}' => {
                    self.advance(ch);
                    self.paren_depth = self.paren_depth.saturating_sub(1);
                    Token::BraceClose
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
                    if self.consume_if('>') {
                        Token::Arrow
                    } else if self.consume_if('=') {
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
                '.' if self.peek_nth_char(1).is_some_and(|c| c.is_ascii_digit()) => {
                    return self.read_number(span);
                }
                '.' => {
                    self.advance(ch);
                    Token::Dot
                }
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

            return Ok(SpannedToken { token, span });
        }
    }

    fn read_string(&mut self, start_span: Span) -> Result<SpannedToken, CompileError> {
        self.advance('"');
        let mut literal = String::new();

        while let Some(ch) = self.peek_char() {
            if ch == '"' {
                self.advance(ch);
                return Ok(SpannedToken {
                    token: Token::StringLiteral(literal),
                    span: start_span,
                });
            }
            if ch == '\\' {
                let esc_span = self.current_span();
                self.advance('\\');
                let Some(next) = self.peek_char() else {
                    return Err(CompileError::UnterminatedString {
                        line: start_span.line,
                        column: start_span.column,
                    });
                };
                let unescaped = match next {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '"' => '"',
                    '\\' => '\\',
                    other => {
                        return Err(CompileError::InvalidEscape {
                            ch: other,
                            line: esc_span.line,
                            column: esc_span.column,
                        });
                    }
                };
                literal.push(unescaped);
                self.advance(next);
                continue;
            }
            literal.push(ch);
            self.advance(ch);
        }

        Err(CompileError::UnterminatedString {
            line: start_span.line,
            column: start_span.column,
        })
    }

    fn read_number(&mut self, start_span: Span) -> Result<SpannedToken, CompileError> {
        let start = self.position;
        let mut is_float = false;

        if self.peek_char() == Some('.') {
            is_float = true;
            self.advance('.');
            self.consume_digits();
        } else {
            self.consume_digits();
            if self.peek_char() == Some('.') {
                is_float = true;
                self.advance('.');
                self.consume_digits();
            }
        }

        if matches!(self.peek_char(), Some('e' | 'E')) {
            let has_valid_exp = match self.peek_nth_char(1) {
                Some('+' | '-') => self.peek_nth_char(2).is_some_and(|c| c.is_ascii_digit()),
                Some(c) => c.is_ascii_digit(),
                None => false,
            };

            if has_valid_exp {
                is_float = true;
                let exp_ch = self.peek_char().expect("checked e/E");
                self.advance(exp_ch);
                if let Some(sign @ ('+' | '-')) = self.peek_char() {
                    self.advance(sign);
                }
                self.consume_digits();
            }
        }

        if let Some(ch) = self.peek_char() {
            if ch.is_alphabetic() || ch == '_' || ch == '.' {
                let err_span = self.current_span();
                return Err(CompileError::UnexpectedCharacter {
                    ch,
                    line: err_span.line,
                    column: err_span.column,
                });
            }
        }

        let raw = self.input[start..self.position].to_string();
        let token = if is_float {
            Token::FloatLiteral(raw)
        } else {
            Token::IntLiteral(raw)
        };

        Ok(SpannedToken {
            token,
            span: start_span,
        })
    }

    fn consume_digits(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() {
                self.advance(ch);
            } else {
                break;
            }
        }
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
            "if" => Token::KeywordIf,
            "elif" => Token::KeywordElif,
            "else" => Token::KeywordElse,
            "while" => Token::KeywordWhile,
            "for" => Token::KeywordFor,
            "in" => Token::KeywordIn,
            "break" => Token::KeywordBreak,
            "continue" => Token::KeywordContinue,
            "pass" => Token::KeywordPass,
            "def" => Token::KeywordDef,
            "struct" => Token::KeywordStruct,
            "enum" => Token::KeywordEnum,
            "match" => Token::KeywordMatch,
            "case" => Token::KeywordCase,
            "return" => Token::KeywordReturn,
            "requires" => Token::KeywordRequires,
            "ensures" => Token::KeywordEnsures,
            "assertf" => Token::KeywordAssertf,
            "import" => Token::KeywordImport,
            "from" => Token::KeywordFrom,
            "as" => Token::KeywordAs,
            "True" => Token::BoolLiteral(true),
            "False" => Token::BoolLiteral(false),
            "None" => Token::NoneLiteral,
            _ if DataType::from_str(word).is_ok() => Token::Type(word.to_string()),
            _ => Token::Identifier(word.to_string()),
        };

        SpannedToken {
            token,
            span: start_span,
        }
    }
}
