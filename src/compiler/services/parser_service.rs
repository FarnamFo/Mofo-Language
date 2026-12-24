use crate::compiler::domain::entities::ast::{
    ASTNode, BinaryOp, BuiltinFn, CompareOp, Expression, Program, UnaryOp,
};
use crate::compiler::domain::entities::token::{Span, SpannedToken, Token};
use crate::compiler::domain::exceptions::compile_error::CompileError;

/// Pure syntax analysis service converting tokens into a `Program` AST.
#[derive(Debug, Default, Clone, Copy)]
pub struct ParserService;

impl ParserService {
    pub fn new() -> Self {
        Self
    }

    /// Parses a slice of spanned tokens into a `Program` with source locations on errors.
    pub fn parse_spanned_program(
        &self,
        tokens: &[SpannedToken],
    ) -> Result<Program, CompileError> {
        let bare: Vec<&Token> = tokens.iter().map(|st| &st.token).collect();
        let spans: Vec<Option<Span>> = tokens.iter().map(|st| Some(st.span)).collect();
        ParseCursor::new(&bare, &spans).parse_all()
    }

    /// Parses a slice of bare tokens into a `Program`.
    pub fn parse_program(&self, tokens: &[Token]) -> Result<Program, CompileError> {
        let bare: Vec<&Token> = tokens.iter().collect();
        let spans: Vec<Option<Span>> = vec![None; tokens.len()];
        ParseCursor::new(&bare, &spans).parse_all()
    }
}

struct ParseCursor<'a> {
    tokens: &'a [&'a Token],
    spans: &'a [Option<Span>],
    position: usize,
}

impl<'a> ParseCursor<'a> {
    fn new(tokens: &'a [&'a Token], spans: &'a [Option<Span>]) -> Self {
        Self {
            tokens,
            spans,
            position: 0,
        }
    }

    fn parse_all(&mut self) -> Result<Program, CompileError> {
        let mut statements = Vec::new();

        while let Some(token) = self.current_token() {
            if *token == Token::Eof {
                break;
            }
            statements.push(self.parse_statement()?);
        }

        Ok(Program { statements })
    }

    fn current_token(&self) -> Option<&Token> {
        self.tokens.get(self.position).copied()
    }

    fn current_span(&self) -> Option<Span> {
        self.spans
            .get(self.position)
            .copied()
            .flatten()
            .or_else(|| self.spans.last().copied().flatten())
    }

    fn peek_token(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.position + offset).copied()
    }

    fn consume(&mut self) {
        self.position += 1;
    }

    fn error(&self, message: impl Into<String>) -> CompileError {
        CompileError::parse(message, self.current_span())
    }

    fn expect(&mut self, expected: &Token, message: &str) -> Result<(), CompileError> {
        if self.current_token() != Some(expected) {
            return Err(self.error(message));
        }
        self.consume();
        Ok(())
    }

    fn parse_statement(&mut self) -> Result<ASTNode, CompileError> {
        match self.current_token() {
            Some(Token::KeywordPrintf) => self.parse_print_statement(),
            Some(Token::Identifier(_)) if self.peek_token(1) == Some(&Token::ParenOpen) => {
                let expr = self.parse_expression()?;
                Ok(ASTNode::ExpressionStatement(Box::new(expr)))
            }
            Some(Token::Identifier(_)) => self.parse_assignment(),
            _ => Err(self.error("Unexpected token at the start of the statement.")),
        }
    }

    fn parse_print_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'printf'
        self.expect(&Token::ParenOpen, "Expected '(' after 'printf'.")?;
        let expression = self.parse_expression()?;
        self.expect(&Token::ParenClose, "Expected ')' after printf argument.")?;
        Ok(ASTNode::PrintStatement(Box::new(expression)))
    }

    fn parse_assignment(&mut self) -> Result<ASTNode, CompileError> {
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error("Expected a variable name."));
        };
        let variable_name = name.clone();
        self.consume();

        if let Some(assign_op) = self.consume_reassignment_op() {
            let value = self.parse_expression()?;
            return Ok(ASTNode::Reassignment {
                name: variable_name,
                op: assign_op,
                value,
            });
        }

        self.expect(
            &Token::Colon,
            &format!("Expected ':' or assignment operator after variable name '{}'.", variable_name),
        )?;

        let Some(Token::Type(var_type)) = self.current_token() else {
            return Err(self.error("Expected a type after ':'."));
        };
        let variable_type = var_type.clone();
        self.consume();

        self.expect(
            &Token::Assign,
            &format!(
                "Expected '=' after variable type '{}' for '{}'.",
                variable_type, variable_name
            ),
        )?;

        let value = self.parse_expression()?;

        Ok(ASTNode::Assignment {
            name: variable_name,
            var_type: variable_type,
            value,
        })
    }

    fn consume_reassignment_op(&mut self) -> Option<Option<BinaryOp>> {
        let mapped = match self.current_token() {
            Some(Token::Assign) => Some(None),
            Some(Token::PlusAssign) => Some(Some(BinaryOp::Add)),
            Some(Token::MinusAssign) => Some(Some(BinaryOp::Sub)),
            Some(Token::StarAssign) => Some(Some(BinaryOp::Mul)),
            Some(Token::SlashAssign) => Some(Some(BinaryOp::Div)),
            Some(Token::DoubleSlashAssign) => Some(Some(BinaryOp::FloorDiv)),
            Some(Token::PercentAssign) => Some(Some(BinaryOp::Mod)),
            Some(Token::DoubleStarAssign) => Some(Some(BinaryOp::Pow)),
            _ => None,
        };
        if mapped.is_some() {
            self.consume();
        }
        mapped
    }

    fn parse_expression(&mut self) -> Result<Expression, CompileError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expression, CompileError> {
        let mut expr = self.parse_and()?;

        while self.current_token() == Some(&Token::KeywordOr) {
            self.consume();
            let right = self.parse_and()?;
            expr = Expression::Binary {
                op: BinaryOp::Or,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }

        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Expression, CompileError> {
        let mut expr = self.parse_not()?;

        while self.current_token() == Some(&Token::KeywordAnd) {
            self.consume();
            let right = self.parse_not()?;
            expr = Expression::Binary {
                op: BinaryOp::And,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }

        Ok(expr)
    }

    fn parse_not(&mut self) -> Result<Expression, CompileError> {
        if self.current_token() == Some(&Token::KeywordNot) {
            self.consume();
            let operand = self.parse_not()?;
            return Ok(Expression::Unary {
                op: UnaryOp::Not,
                operand: Box::new(operand),
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expression, CompileError> {
        let left = self.parse_additive()?;
        let mut comparisons = Vec::new();

        loop {
            let op = match self.current_token() {
                Some(Token::EqualEqual) => CompareOp::Eq,
                Some(Token::NotEqual) => CompareOp::Ne,
                Some(Token::Less) => CompareOp::Lt,
                Some(Token::LessEqual) => CompareOp::Le,
                Some(Token::Greater) => CompareOp::Gt,
                Some(Token::GreaterEqual) => CompareOp::Ge,
                _ => break,
            };
            self.consume();
            let right = self.parse_additive()?;
            comparisons.push((op, right));
        }

        if comparisons.is_empty() {
            Ok(left)
        } else {
            Ok(Expression::Comparison {
                left: Box::new(left),
                comparisons,
            })
        }
    }

    fn parse_additive(&mut self) -> Result<Expression, CompileError> {
        let mut expr = self.parse_multiplicative()?;

        loop {
            let op = match self.current_token() {
                Some(Token::Plus) => BinaryOp::Add,
                Some(Token::Minus) => BinaryOp::Sub,
                _ => break,
            };
            self.consume();
            let right = self.parse_multiplicative()?;
            expr = Expression::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }

        Ok(expr)
    }

    fn parse_multiplicative(&mut self) -> Result<Expression, CompileError> {
        let mut expr = self.parse_unary()?;

        loop {
            let op = match self.current_token() {
                Some(Token::Star) => BinaryOp::Mul,
                Some(Token::Slash) => BinaryOp::Div,
                Some(Token::DoubleSlash) => BinaryOp::FloorDiv,
                Some(Token::Percent) => BinaryOp::Mod,
                _ => break,
            };
            self.consume();
            let right = self.parse_unary()?;
            expr = Expression::Binary {
                op,
                left: Box::new(expr),
                right: Box::new(right),
            };
        }

        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expression, CompileError> {
        match self.current_token() {
            Some(Token::Plus) => {
                self.consume();
                let operand = self.parse_unary()?;
                Ok(Expression::Unary {
                    op: UnaryOp::Plus,
                    operand: Box::new(operand),
                })
            }
            Some(Token::Minus) => {
                if let Some(Token::IntLiteral(raw)) = self.peek_token(1) {
                    if raw == "9223372036854775808"
                        && self.peek_token(2) != Some(&Token::DoubleStar)
                    {
                        self.consume();
                        self.consume();
                        return Ok(Expression::IntLiteral(i64::MIN));
                    }
                }
                self.consume();
                let operand = self.parse_unary()?;
                Ok(Expression::Unary {
                    op: UnaryOp::Minus,
                    operand: Box::new(operand),
                })
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<Expression, CompileError> {
        let base = self.parse_primary()?;

        if self.current_token() == Some(&Token::DoubleStar) {
            self.consume();
            let exponent = self.parse_unary()?;
            return Ok(Expression::Binary {
                op: BinaryOp::Pow,
                left: Box::new(base),
                right: Box::new(exponent),
            });
        }

        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<Expression, CompileError> {
        match self.current_token() {
            Some(Token::StringLiteral(value)) => {
                let expr = Expression::StringLiteral(value.clone());
                self.consume();
                Ok(expr)
            }
            Some(Token::IntLiteral(raw)) => {
                let span = self.current_span();
                let raw_digits = raw.clone();
                self.consume();
                raw_digits
                    .parse::<i64>()
                    .map(Expression::IntLiteral)
                    .map_err(|_| {
                        CompileError::parse(
                            format!("Invalid integer literal '{}'.", raw_digits),
                            span,
                        )
                    })
            }
            Some(Token::BoolLiteral(value)) => {
                let expr = Expression::BoolLiteral(*value);
                self.consume();
                Ok(expr)
            }
            Some(Token::ParenOpen) => {
                self.consume();
                let expr = self.parse_expression()?;
                self.expect(&Token::ParenClose, "Expected ')' after expression.")?;
                Ok(expr)
            }
            Some(Token::Identifier(name)) => {
                let call_span = self.current_span();
                let ident = name.clone();
                self.consume();
                if self.current_token() == Some(&Token::ParenOpen) {
                    self.parse_builtin_call(&ident, call_span)
                } else {
                    Ok(Expression::Variable(ident))
                }
            }
            _ => Err(self.error(
                "Expected a literal, variable name, parenthesized expression, or function call.",
            )),
        }
    }

    fn parse_builtin_call(
        &mut self,
        name: &str,
        call_span: Option<Span>,
    ) -> Result<Expression, CompileError> {
        let Some(func) = BuiltinFn::from_name(name) else {
            return Err(CompileError::parse(
                format!("Unknown function '{}'.", name),
                call_span,
            ));
        };

        self.consume(); // '('
        let mut args = Vec::new();

        if self.current_token() != Some(&Token::ParenClose) {
            loop {
                args.push(self.parse_expression()?);
                if self.current_token() == Some(&Token::Comma) {
                    self.consume();
                } else {
                    break;
                }
            }
        }

        self.expect(
            &Token::ParenClose,
            &format!("Expected ')' after {} argument.", func.as_str()),
        )?;

        Self::validate_arity(func, args.len(), call_span)?;

        Ok(Expression::BuiltinCall { func, args })
    }

    fn validate_arity(
        func: BuiltinFn,
        count: usize,
        call_span: Option<Span>,
    ) -> Result<(), CompileError> {
        let valid = match func {
            BuiltinFn::Inputf | BuiltinFn::Intf | BuiltinFn::Strf | BuiltinFn::Boolf => {
                count <= 1
            }
            BuiltinFn::Typef | BuiltinFn::Absf => count == 1,
            BuiltinFn::Powf => count == 2 || count == 3,
            BuiltinFn::Minf | BuiltinFn::Maxf => count >= 1,
        };

        if valid {
            return Ok(());
        }

        let expected = match func {
            BuiltinFn::Inputf | BuiltinFn::Intf | BuiltinFn::Strf | BuiltinFn::Boolf => "0 or 1",
            BuiltinFn::Typef | BuiltinFn::Absf => "1",
            BuiltinFn::Powf => "2 or 3",
            BuiltinFn::Minf | BuiltinFn::Maxf => "at least 1",
        };

        Err(CompileError::parse(
            format!(
                "{}() expected {} argument(s), got {}.",
                func.as_str(),
                expected,
                count
            ),
            call_span,
        ))
    }
}
