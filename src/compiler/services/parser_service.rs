use crate::compiler::domain::entities::ast::{
    ASTNode, BinaryOp, BuiltinFn, CompareOp, EnumVariantDef, Expression, FunctionContracts,
    MatchArm, MatchPattern, Parameter, Program, Spanned, StructMethod, UnaryOp,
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

    /// Parses REPL input, falling back to a standalone expression statement for bare expressions.
    pub fn parse_repl_spanned(&self, tokens: &[SpannedToken]) -> Result<Program, CompileError> {
        match self.parse_spanned_program(tokens) {
            Ok(program) => Ok(program),
            Err(orig_err) => {
                let bare: Vec<&Token> = tokens.iter().map(|st| &st.token).collect();
                let spans: Vec<Option<Span>> = tokens.iter().map(|st| Some(st.span)).collect();
                let mut cursor = ParseCursor::new(&bare, &spans);
                cursor.skip_newlines();

                if cursor.should_try_bare_expression() {
                    if let Ok(expr) = cursor.parse_expression() {
                        cursor.skip_newlines();
                        if cursor.current_token() == Some(&Token::Eof) {
                            let span = expr.span;
                            return Ok(Program {
                                statements: vec![Spanned::new(
                                    ASTNode::ExpressionStatement(Box::new(expr)),
                                    span,
                                )],
                            });
                        }
                    }
                }

                Err(orig_err)
            }
        }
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
    loop_depth: usize,
    function_depth: usize,
}

impl<'a> ParseCursor<'a> {
    fn new(tokens: &'a [&'a Token], spans: &'a [Option<Span>]) -> Self {
        Self {
            tokens,
            spans,
            position: 0,
            loop_depth: 0,
            function_depth: 0,
        }
    }

    fn parse_all(&mut self) -> Result<Program, CompileError> {
        let mut statements = Vec::new();
        self.skip_newlines();

        while let Some(token) = self.current_token() {
            if *token == Token::Eof {
                break;
            }
            statements.push(self.parse_statement()?);
            self.skip_newlines();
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

    fn skip_newlines(&mut self) {
        while self.current_token() == Some(&Token::Newline) {
            self.consume();
        }
    }

    fn should_try_bare_expression(&self) -> bool {
        let statement_start = matches!(
            self.current_token(),
            Some(
                Token::KeywordPrintf
                    | Token::KeywordAssertf
                    | Token::KeywordRequires
                    | Token::KeywordEnsures
                    | Token::KeywordImport
                    | Token::KeywordFrom
                    | Token::KeywordIf
                    | Token::KeywordElif
                    | Token::KeywordElse
                    | Token::KeywordWhile
                    | Token::KeywordFor
                    | Token::KeywordDef
                    | Token::KeywordStruct
                    | Token::KeywordEnum
                    | Token::KeywordMatch
                    | Token::KeywordCase
                    | Token::KeywordReturn
                    | Token::KeywordBreak
                    | Token::KeywordContinue
                    | Token::KeywordPass
                    | Token::Eof
            )
        );
        if statement_start {
            return false;
        }

        let is_assignment_target = matches!(self.current_token(), Some(Token::Identifier(_)))
            && matches!(
                self.peek_token(1),
                Some(
                    Token::Colon
                        | Token::Assign
                        | Token::PlusAssign
                        | Token::MinusAssign
                        | Token::StarAssign
                        | Token::DoubleStarAssign
                        | Token::SlashAssign
                        | Token::DoubleSlashAssign
                        | Token::PercentAssign
                )
            );

        !is_assignment_target
    }

    fn consume_statement_end(&mut self) -> Result<(), CompileError> {
        match self.current_token() {
            Some(Token::Newline) => {
                self.consume();
                Ok(())
            }
            Some(Token::Dedent | Token::Eof) | None => Ok(()),
            _ => Err(self.error("Expected newline after statement.")),
        }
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

    fn parse_statement(&mut self) -> Result<Spanned<ASTNode>, CompileError> {
        let span = self.current_span();
        let node = match self.current_token() {
            Some(Token::KeywordIf) => self.parse_if_statement()?,
            Some(Token::KeywordWhile) => self.parse_while_statement()?,
            Some(Token::KeywordFor) => self.parse_for_statement()?,
            Some(Token::KeywordDef) => self.parse_function_def()?,
            Some(Token::KeywordStruct) => self.parse_struct_def()?,
            Some(Token::KeywordEnum) => self.parse_enum_def()?,
            Some(Token::KeywordMatch) => self.parse_match_statement()?,
            Some(Token::KeywordCase) => {
                return Err(self.error("'case' is only allowed inside a 'match' statement."));
            }
            Some(Token::KeywordReturn) => self.parse_return_statement()?,
            Some(Token::KeywordBreak) => {
                if self.loop_depth == 0 {
                    return Err(self.error("'break' outside loop."));
                }
                self.consume();
                self.consume_statement_end()?;
                ASTNode::Break
            }
            Some(Token::KeywordContinue) => {
                if self.loop_depth == 0 {
                    return Err(self.error("'continue' outside loop."));
                }
                self.consume();
                self.consume_statement_end()?;
                ASTNode::Continue
            }
            Some(Token::KeywordPass) => {
                self.consume();
                self.consume_statement_end()?;
                ASTNode::Pass
            }
            Some(Token::KeywordPrintf) => {
                let stmt = self.parse_print_statement()?;
                self.consume_statement_end()?;
                stmt
            }
            Some(Token::KeywordAssertf) => {
                let stmt = self.parse_assert_statement()?;
                self.consume_statement_end()?;
                stmt
            }
            Some(Token::KeywordImport) => {
                let stmt = self.parse_import_statement()?;
                self.consume_statement_end()?;
                stmt
            }
            Some(Token::KeywordFrom) => {
                let stmt = self.parse_from_import_statement()?;
                self.consume_statement_end()?;
                stmt
            }
            Some(Token::KeywordRequires | Token::KeywordEnsures) => {
                return Err(self.error(
                    "'requires'/'ensures' contracts are only allowed at the top of a function body.",
                ));
            }
            Some(Token::Identifier(_))
                if matches!(
                    self.peek_token(1),
                    Some(Token::ParenOpen | Token::BracketOpen | Token::Dot)
                ) =>
            {
                let expr = self.parse_expression()?;
                if let Some(assign_op) = self.consume_reassignment_op() {
                    let value = self.parse_expression()?;
                    self.consume_statement_end()?;
                    match expr.node {
                        Expression::Index { target, index } => ASTNode::IndexReassignment {
                            target: *target,
                            index: *index,
                            op: assign_op,
                            value,
                        },
                        Expression::MemberAccess { object, member } => ASTNode::FieldReassignment {
                            target: *object,
                            field: member,
                            op: assign_op,
                            value,
                        },
                        _ => {
                            return Err(CompileError::parse(
                                "Invalid assignment target.",
                                expr.span,
                            ));
                        }
                    }
                } else {
                    self.consume_statement_end()?;
                    ASTNode::ExpressionStatement(Box::new(expr))
                }
            }
            Some(Token::Identifier(_)) => {
                let stmt = self.parse_assignment()?;
                self.consume_statement_end()?;
                stmt
            }
            _ => return Err(self.error("Unexpected token at the start of the statement.")),
        };
        Ok(Spanned::new(node, span))
    }

    fn parse_block(&mut self) -> Result<Vec<Spanned<ASTNode>>, CompileError> {
        self.expect(&Token::Colon, "Expected ':' to start block.")?;
        self.expect(&Token::Newline, "Expected newline after ':'.")?;
        self.skip_newlines();
        self.expect(&Token::Indent, "Expected an indented block.")?;

        let mut body = Vec::new();
        while let Some(token) = self.current_token() {
            if *token == Token::Dedent || *token == Token::Eof {
                break;
            }
            body.push(self.parse_statement()?);
            self.skip_newlines();
        }

        if body.is_empty() {
            return Err(self.error("Expected an indented block."));
        }

        self.expect(&Token::Dedent, "Expected dedent at end of block.")?;
        Ok(body)
    }

    fn parse_if_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'if'
        let cond = self.parse_expression()?;
        let body = self.parse_block()?;
        let mut branches = vec![(cond, body)];

        while self.current_token() == Some(&Token::KeywordElif) {
            self.consume();
            let elif_cond = self.parse_expression()?;
            let elif_body = self.parse_block()?;
            branches.push((elif_cond, elif_body));
        }

        let else_body = if self.current_token() == Some(&Token::KeywordElse) {
            self.consume();
            Some(self.parse_block()?)
        } else {
            None
        };

        Ok(ASTNode::If {
            branches,
            else_body,
        })
    }

    fn parse_while_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'while'
        let condition = self.parse_expression()?;
        self.loop_depth += 1;
        let body_res = self.parse_block();
        self.loop_depth -= 1;
        Ok(ASTNode::While {
            condition,
            body: body_res?,
        })
    }

    fn parse_for_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'for'
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error("Expected loop variable name after 'for'."));
        };
        let var_name = name.clone();
        self.consume();

        self.expect(&Token::KeywordIn, "Expected 'in' after loop variable.")?;

        let is_rangef = matches!(self.current_token(), Some(Token::Identifier(id)) if id == "rangef")
            && self.peek_token(1) == Some(&Token::ParenOpen);

        if is_rangef {
            let range_span = self.current_span();
            self.consume(); // 'rangef'
            self.expect(&Token::ParenOpen, "Expected '(' after 'rangef'.")?;
            let args = self.parse_argument_list()?;
            self.expect(&Token::ParenClose, "Expected ')' after rangef arguments.")?;

            if args.is_empty() || args.len() > 3 {
                return Err(CompileError::parse(
                    format!("rangef() expected 1 to 3 arguments, got {}.", args.len()),
                    range_span,
                ));
            }

            self.loop_depth += 1;
            let body_res = self.parse_block();
            self.loop_depth -= 1;

            Ok(ASTNode::ForRange {
                var_name,
                args,
                body: body_res?,
            })
        } else {
            let iterable = self.parse_expression()?;
            self.loop_depth += 1;
            let body_res = self.parse_block();
            self.loop_depth -= 1;

            Ok(ASTNode::ForEach {
                var_name,
                iterable,
                body: body_res?,
            })
        }
    }

    fn parse_struct_def(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'struct'
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error("Expected struct name after 'struct'."));
        };
        let struct_name = name.clone();
        self.consume();

        self.expect(&Token::Colon, "Expected ':' after struct name.")?;
        self.expect(&Token::Newline, "Expected newline after ':'.")?;
        self.skip_newlines();
        self.expect(&Token::Indent, "Expected an indented block inside struct.")?;

        let mut fields = Vec::new();
        let mut invariants = Vec::new();
        let mut methods = Vec::new();

        while let Some(token) = self.current_token() {
            match token {
                Token::Newline => {
                    self.consume();
                }
                Token::Dedent | Token::Eof => break,
                Token::KeywordRequires => {
                    self.consume();
                    let expr = self.parse_expression()?;
                    self.consume_statement_end()?;
                    invariants.push(expr);
                }
                Token::KeywordDef => {
                    methods.push(self.parse_struct_method(&struct_name)?);
                }
                Token::Identifier(field_name) => {
                    let f_name = field_name.clone();
                    self.consume();
                    self.expect(
                        &Token::Colon,
                        &format!("Expected ':' after struct field '{}'.", f_name),
                    )?;
                    let var_type = self.parse_type_annotation("Expected a type after ':'.")?;
                    self.consume_statement_end()?;
                    fields.push(Parameter {
                        name: f_name,
                        var_type,
                    });
                }
                _ => {
                    return Err(self.error(
                        "Expected field declaration ('name: type'), 'requires' invariant, or 'def' method inside struct.",
                    ));
                }
            }
        }

        if self.current_token() == Some(&Token::Dedent) {
            self.consume();
        }
        if fields.is_empty() {
            return Err(self.error(format!(
                "Struct '{}' must declare at least one field.",
                struct_name
            )));
        }

        Ok(ASTNode::StructDef {
            name: struct_name,
            fields,
            invariants,
            methods,
        })
    }

    fn parse_enum_def(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'enum'
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error("Expected enum name after 'enum'."));
        };
        let enum_name = name.clone();
        self.consume();

        self.expect(&Token::Colon, "Expected ':' after enum name.")?;
        self.expect(&Token::Newline, "Expected newline after ':'.")?;
        self.skip_newlines();
        self.expect(&Token::Indent, "Expected an indented block inside enum.")?;

        let mut variants = Vec::new();
        while let Some(token) = self.current_token() {
            match token {
                Token::Newline => {
                    self.consume();
                }
                Token::Dedent | Token::Eof => break,
                Token::Identifier(variant_name) => {
                    let v_name = variant_name.clone();
                    self.consume();
                    let mut payload_types = Vec::new();
                    if self.current_token() == Some(&Token::ParenOpen) {
                        self.consume(); // '('
                        if self.current_token() != Some(&Token::ParenClose) {
                            loop {
                                payload_types.push(self.parse_type_annotation(
                                    "Expected payload field type inside enum variant.",
                                )?);
                                if self.current_token() == Some(&Token::Comma) {
                                    self.consume();
                                } else {
                                    break;
                                }
                            }
                        }
                        self.expect(
                            &Token::ParenClose,
                            &format!("Expected ')' after enum variant '{}'.", v_name),
                        )?;
                    }
                    self.consume_statement_end()?;
                    variants.push(EnumVariantDef {
                        name: v_name,
                        payload_types,
                    });
                }
                _ => {
                    return Err(self.error(
                        "Expected variant name ('Name' or 'Name(T, ...)') inside enum.",
                    ));
                }
            }
        }

        if self.current_token() == Some(&Token::Dedent) {
            self.consume();
        }
        if variants.is_empty() {
            return Err(self.error(format!(
                "Enum '{}' must declare at least one variant.",
                enum_name
            )));
        }

        Ok(ASTNode::EnumDef {
            name: enum_name,
            variants,
        })
    }

    fn parse_match_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'match'
        let subject = self.parse_expression()?;
        self.expect(&Token::Colon, "Expected ':' after match expression.")?;
        self.expect(&Token::Newline, "Expected newline after ':'.")?;
        self.skip_newlines();
        self.expect(&Token::Indent, "Expected an indented block inside match.")?;

        let mut arms = Vec::new();
        while let Some(token) = self.current_token() {
            match token {
                Token::Newline => {
                    self.consume();
                }
                Token::Dedent | Token::Eof => break,
                Token::KeywordCase => {
                    let arm_span = self.current_span();
                    self.consume(); // 'case'
                    let pattern = self.parse_match_pattern()?;
                    let body = self.parse_block()?;
                    arms.push(MatchArm {
                        pattern,
                        body,
                        span: arm_span,
                    });
                }
                _ => {
                    return Err(self.error("Expected 'case <pattern>:' inside match statement."));
                }
            }
        }

        if self.current_token() == Some(&Token::Dedent) {
            self.consume();
        }
        if arms.is_empty() {
            return Err(self.error("match statement must contain at least one 'case' arm."));
        }

        Ok(ASTNode::Match { subject, arms })
    }

    fn parse_match_pattern(&mut self) -> Result<MatchPattern, CompileError> {
        let span = self.current_span();
        match self.current_token() {
            Some(Token::NoneLiteral) => {
                self.consume();
                Ok(MatchPattern::None)
            }
            Some(Token::BoolLiteral(b)) => {
                let val = *b;
                self.consume();
                Ok(MatchPattern::BoolLiteral(val))
            }
            Some(Token::StringLiteral(s)) => {
                let val = s.clone();
                self.consume();
                Ok(MatchPattern::StrLiteral(val))
            }
            Some(Token::IntLiteral(raw)) => {
                let raw_digits = raw.clone();
                self.consume();
                raw_digits
                    .parse::<i64>()
                    .map(MatchPattern::IntLiteral)
                    .map_err(|_| {
                        CompileError::parse(
                            format!("Invalid integer literal '{}'.", raw_digits),
                            span,
                        )
                    })
            }
            Some(Token::Minus) => {
                self.consume();
                let Some(Token::IntLiteral(raw)) = self.current_token() else {
                    return Err(self.error("Expected integer literal after '-' in case pattern."));
                };
                let raw_digits = raw.clone();
                self.consume();
                let negated = format!("-{}", raw_digits);
                negated
                    .parse::<i64>()
                    .map(MatchPattern::IntLiteral)
                    .map_err(|_| {
                        CompileError::parse(
                            format!("Invalid integer literal '-{}'.", raw_digits),
                            span,
                        )
                    })
            }
            Some(Token::Identifier(id)) if id == "_" => {
                self.consume();
                Ok(MatchPattern::Wildcard)
            }
            Some(Token::Identifier(id))
                if (id == "Ok" || id == "Err" || id == "Some")
                    && self.peek_token(1) == Some(&Token::ParenOpen) =>
            {
                let kind = id.clone();
                self.consume();
                self.expect(&Token::ParenOpen, "Expected '(' in pattern.")?;
                let Some(Token::Identifier(binding)) = self.current_token() else {
                    return Err(self.error(format!("Expected variable binding inside '{}()'.", kind)));
                };
                let bind_name = binding.clone();
                self.consume();
                self.expect(&Token::ParenClose, "Expected ')' after pattern binding.")?;
                match kind.as_str() {
                    "Ok" => Ok(MatchPattern::Ok { binding: bind_name }),
                    "Err" => Ok(MatchPattern::Err { binding: bind_name }),
                    _ => Ok(MatchPattern::Some { binding: bind_name }),
                }
            }
            Some(Token::Identifier(enum_name)) if self.peek_token(1) == Some(&Token::Dot) => {
                let e_name = enum_name.clone();
                self.consume();
                self.expect(&Token::Dot, "Expected '.' after enum name in pattern.")?;
                let Some(Token::Identifier(variant_name)) = self.current_token() else {
                    return Err(self.error("Expected variant name after '.' in pattern."));
                };
                let v_name = variant_name.clone();
                self.consume();

                let mut bindings = Vec::new();
                if self.current_token() == Some(&Token::ParenOpen) {
                    self.consume();
                    if self.current_token() != Some(&Token::ParenClose) {
                        loop {
                            let Some(Token::Identifier(b)) = self.current_token() else {
                                return Err(self.error("Expected identifier binding inside variant pattern."));
                            };
                            bindings.push(b.clone());
                            self.consume();
                            if self.current_token() == Some(&Token::Comma) {
                                self.consume();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(&Token::ParenClose, "Expected ')' after variant bindings.")?;
                }
                Ok(MatchPattern::EnumVariant {
                    enum_name: e_name,
                    variant: v_name,
                    bindings,
                })
            }
            _ => Err(self.error(
                "Expected pattern ('Enum.Variant', 'Ok(x)', 'Err(e)', 'Some(x)', 'None', literal, or '_') after 'case'.",
            )),
        }
    }

    fn parse_struct_method(&mut self, struct_name: &str) -> Result<StructMethod, CompileError> {
        self.consume(); // 'def'
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error(format!(
                "Expected method name after 'def' inside struct '{}'.",
                struct_name
            )));
        };
        let method_name = name.clone();
        self.consume();

        self.expect(&Token::ParenOpen, "Expected '(' after method name.")?;
        match self.current_token() {
            Some(Token::Identifier(first)) if first == "self" => {
                self.consume();
            }
            _ => {
                return Err(self.error(format!(
                    "Struct method '{}.{}()' must take 'self' as its first parameter.",
                    struct_name, method_name
                )));
            }
        }
        let mut params = Vec::new();
        if self.current_token() == Some(&Token::Comma) {
            self.consume();
            params = self.parse_typed_params()?;
        }
        self.expect(&Token::ParenClose, "Expected ')' after method parameters.")?;

        let return_type = if self.current_token() == Some(&Token::Arrow) {
            self.consume();
            Some(self.parse_type_annotation("Expected return type after '->'.")?)
        } else {
            None
        };

        let saved_loop_depth = self.loop_depth;
        self.loop_depth = 0;
        self.function_depth += 1;
        let result = self.parse_function_block();
        self.function_depth -= 1;
        self.loop_depth = saved_loop_depth;

        let (contracts, body) = result?;
        Ok(StructMethod {
            name: method_name,
            params,
            return_type,
            contracts,
            body,
        })
    }

    fn parse_typed_params(&mut self) -> Result<Vec<Parameter>, CompileError> {
        let mut params = Vec::new();
        if self.current_token() != Some(&Token::ParenClose) {
            loop {
                let Some(Token::Identifier(param_name)) = self.current_token() else {
                    return Err(self.error("Expected parameter name."));
                };
                let p_name = param_name.clone();
                self.consume();

                self.expect(
                    &Token::Colon,
                    &format!("Expected ':' after parameter '{}'.", p_name),
                )?;

                let param_type = self.parse_type_annotation("Expected parameter type after ':'.")?;

                params.push(Parameter {
                    name: p_name,
                    var_type: param_type,
                });

                if self.current_token() == Some(&Token::Comma) {
                    self.consume();
                } else {
                    break;
                }
            }
        }
        Ok(params)
    }

    fn parse_function_def(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'def'
        let Some(Token::Identifier(name)) = self.current_token() else {
            return Err(self.error("Expected function name after 'def'."));
        };
        let fn_name = name.clone();
        self.consume();

        self.expect(&Token::ParenOpen, "Expected '(' after function name.")?;
        let params = self.parse_typed_params()?;
        self.expect(&Token::ParenClose, "Expected ')' after function parameters.")?;

        let return_type = if self.current_token() == Some(&Token::Arrow) {
            self.consume();
            Some(self.parse_type_annotation("Expected return type after '->'.")?)
        } else {
            None
        };

        let saved_loop_depth = self.loop_depth;
        self.loop_depth = 0;
        self.function_depth += 1;
        let result = self.parse_function_block();
        self.function_depth -= 1;
        self.loop_depth = saved_loop_depth;

        let (contracts, body) = result?;

        Ok(ASTNode::FunctionDef {
            name: fn_name,
            params,
            return_type,
            contracts,
            body,
        })
    }

    fn parse_function_block(
        &mut self,
    ) -> Result<(FunctionContracts, Vec<Spanned<ASTNode>>), CompileError> {
        self.expect(&Token::Colon, "Expected ':' to start function body.")?;
        self.expect(&Token::Newline, "Expected newline after ':'.")?;
        self.skip_newlines();
        self.expect(&Token::Indent, "Expected an indented block.")?;

        let mut requires = Vec::new();
        let mut ensures = Vec::new();

        while let Some(token) = self.current_token() {
            match token {
                Token::KeywordRequires => {
                    self.consume();
                    requires.push(self.parse_expression()?);
                    self.consume_statement_end()?;
                    self.skip_newlines();
                }
                Token::KeywordEnsures => {
                    self.consume();
                    ensures.push(self.parse_expression()?);
                    self.consume_statement_end()?;
                    self.skip_newlines();
                }
                _ => break,
            }
        }

        let mut body = Vec::new();
        while let Some(token) = self.current_token() {
            if *token == Token::Dedent || *token == Token::Eof {
                break;
            }
            body.push(self.parse_statement()?);
            self.skip_newlines();
        }

        if body.is_empty() {
            return Err(self.error(
                "Function body cannot be empty; add statements or 'pass' after contracts.",
            ));
        }

        self.expect(&Token::Dedent, "Expected dedent at end of function block.")?;
        Ok((FunctionContracts { requires, ensures }, body))
    }

    fn parse_assert_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'assertf'
        self.expect(&Token::ParenOpen, "Expected '(' after 'assertf'.")?;
        let args = self.parse_argument_list()?;
        self.expect(&Token::ParenClose, "Expected ')' after assertf arguments.")?;

        if args.is_empty() || args.len() > 2 {
            return Err(self.error(&format!(
                "assertf() expected 1 or 2 argument(s), got {}.",
                args.len()
            )));
        }

        let mut iter = args.into_iter();
        let condition = iter.next().expect("1 or 2 args");
        let message = iter.next();
        Ok(ASTNode::Assert { condition, message })
    }

    fn parse_return_statement(&mut self) -> Result<ASTNode, CompileError> {
        if self.function_depth == 0 {
            return Err(self.error("'return' outside function."));
        }
        self.consume(); // 'return'

        let expr = match self.current_token() {
            Some(Token::Newline | Token::Dedent | Token::Eof) | None => None,
            _ => Some(self.parse_expression()?),
        };

        self.consume_statement_end()?;
        Ok(ASTNode::Return(expr))
    }

    fn parse_module_path(&mut self) -> Result<Vec<String>, CompileError> {
        let mut parts = Vec::new();
        let mut leading_dots = 0usize;
        while self.current_token() == Some(&Token::Dot) {
            self.consume();
            leading_dots += 1;
        }
        if leading_dots > 1 {
            for _ in 0..(leading_dots - 1) {
                parts.push("..".to_string());
            }
        }

        let Some(Token::Identifier(first)) = self.current_token() else {
            return Err(self.error("Expected module name."));
        };
        parts.push(first.clone());
        self.consume();

        while self.current_token() == Some(&Token::Dot) {
            self.consume();
            let Some(Token::Identifier(part)) = self.current_token() else {
                return Err(self.error("Expected identifier after '.' in module path."));
            };
            parts.push(part.clone());
            self.consume();
        }
        Ok(parts)
    }

    fn parse_import_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'import'
        let module_path = self.parse_module_path()?;
        let alias = if self.current_token() == Some(&Token::KeywordAs) {
            self.consume();
            let Some(Token::Identifier(name)) = self.current_token() else {
                return Err(self.error("Expected alias name after 'as'."));
            };
            let alias_name = name.clone();
            self.consume();
            Some(alias_name)
        } else {
            None
        };
        Ok(ASTNode::Import {
            module_path,
            alias,
            names: None,
        })
    }

    fn parse_from_import_statement(&mut self) -> Result<ASTNode, CompileError> {
        self.consume(); // 'from'
        let module_path = self.parse_module_path()?;
        self.expect(&Token::KeywordImport, "Expected 'import' after module path.")?;

        let mut names = Vec::new();
        loop {
            let Some(Token::Identifier(name)) = self.current_token() else {
                return Err(self.error("Expected symbol name to import."));
            };
            let sym_name = name.clone();
            self.consume();
            let sym_alias = if self.current_token() == Some(&Token::KeywordAs) {
                self.consume();
                let Some(Token::Identifier(alias_id)) = self.current_token() else {
                    return Err(self.error("Expected alias name after 'as'."));
                };
                let alias_str = alias_id.clone();
                self.consume();
                Some(alias_str)
            } else {
                None
            };
            names.push((sym_name, sym_alias));
            if self.current_token() == Some(&Token::Comma) {
                self.consume();
            } else {
                break;
            }
        }

        Ok(ASTNode::Import {
            module_path,
            alias: None,
            names: Some(names),
        })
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
            &format!(
                "Expected ':' or assignment operator after variable name '{}'.",
                variable_name
            ),
        )?;

        let variable_type = self.parse_type_annotation("Expected a type after ':'.")?;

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

    fn parse_type_annotation(&mut self, missing_msg: &str) -> Result<String, CompileError> {
        match self.current_token() {
            Some(Token::Type(t)) => {
                let ty = t.clone();
                self.consume();
                Ok(ty)
            }
            Some(Token::Identifier(id)) if id == "list" => {
                self.consume();
                self.expect(&Token::BracketOpen, "Expected '[' after 'list' type.")?;
                let inner = self.parse_type_annotation("Expected element type inside 'list[...]'.")?;
                self.expect(&Token::BracketClose, "Expected ']' after list element type.")?;
                Ok(format!("list[{}]", inner))
            }
            Some(Token::Identifier(id)) if id == "dict" => {
                self.consume();
                self.expect(&Token::BracketOpen, "Expected '[' after 'dict' type.")?;
                let key_ty =
                    self.parse_type_annotation("Expected key type inside 'dict[K, V]'.")?;
                self.expect(&Token::Comma, "Expected ',' between dict key and value types.")?;
                let val_ty =
                    self.parse_type_annotation("Expected value type inside 'dict[K, V]'.")?;
                self.expect(&Token::BracketClose, "Expected ']' after dict value type.")?;
                Ok(format!("dict[{}, {}]", key_ty, val_ty))
            }
            Some(Token::Identifier(id)) if id == "Option" => {
                self.consume();
                self.expect(&Token::BracketOpen, "Expected '[' after 'Option' type.")?;
                let inner =
                    self.parse_type_annotation("Expected inner type inside 'Option[...]'.")?;
                self.expect(&Token::BracketClose, "Expected ']' after Option inner type.")?;
                Ok(format!("Option[{}]", inner))
            }
            Some(Token::Identifier(id)) if id == "Result" => {
                self.consume();
                self.expect(&Token::BracketOpen, "Expected '[' after 'Result' type.")?;
                let ok_ty =
                    self.parse_type_annotation("Expected ok type inside 'Result[T, E]'.")?;
                self.expect(&Token::Comma, "Expected ',' between Result ok and error types.")?;
                let err_ty =
                    self.parse_type_annotation("Expected error type inside 'Result[T, E]'.")?;
                self.expect(&Token::BracketClose, "Expected ']' after Result error type.")?;
                Ok(format!("Result[{}, {}]", ok_ty, err_ty))
            }
            Some(Token::Identifier(id)) => {
                let ty = id.clone();
                self.consume();
                Ok(ty)
            }
            _ => Err(self.error(missing_msg)),
        }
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

    fn parse_argument_list(&mut self) -> Result<Vec<Spanned<Expression>>, CompileError> {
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
        Ok(args)
    }

    fn parse_expression(&mut self) -> Result<Spanned<Expression>, CompileError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let mut expr = self.parse_and()?;

        while self.current_token() == Some(&Token::KeywordOr) {
            let span = expr.span;
            self.consume();
            let right = self.parse_and()?;
            expr = Spanned::new(
                Expression::Binary {
                    op: BinaryOp::Or,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }

        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let mut expr = self.parse_not()?;

        while self.current_token() == Some(&Token::KeywordAnd) {
            let span = expr.span;
            self.consume();
            let right = self.parse_not()?;
            expr = Spanned::new(
                Expression::Binary {
                    op: BinaryOp::And,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }

        Ok(expr)
    }

    fn parse_not(&mut self) -> Result<Spanned<Expression>, CompileError> {
        if self.current_token() == Some(&Token::KeywordNot) {
            let span = self.current_span();
            self.consume();
            let operand = self.parse_not()?;
            return Ok(Spanned::new(
                Expression::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(operand),
                },
                span,
            ));
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let left = self.parse_additive()?;
        let span = left.span;
        let mut comparisons = Vec::new();

        loop {
            let op = match self.current_token() {
                Some(Token::EqualEqual) => CompareOp::Eq,
                Some(Token::NotEqual) => CompareOp::Ne,
                Some(Token::Less) => CompareOp::Lt,
                Some(Token::LessEqual) => CompareOp::Le,
                Some(Token::Greater) => CompareOp::Gt,
                Some(Token::GreaterEqual) => CompareOp::Ge,
                Some(Token::KeywordIn) => CompareOp::In,
                Some(Token::KeywordNot) if self.peek_token(1) == Some(&Token::KeywordIn) => {
                    self.consume();
                    CompareOp::NotIn
                }
                _ => break,
            };
            self.consume();
            let right = self.parse_additive()?;
            comparisons.push((op, right));
        }

        if comparisons.is_empty() {
            Ok(left)
        } else {
            Ok(Spanned::new(
                Expression::Comparison {
                    left: Box::new(left),
                    comparisons,
                },
                span,
            ))
        }
    }

    fn parse_additive(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let mut expr = self.parse_multiplicative()?;

        loop {
            let op = match self.current_token() {
                Some(Token::Plus) => BinaryOp::Add,
                Some(Token::Minus) => BinaryOp::Sub,
                _ => break,
            };
            let span = expr.span;
            self.consume();
            let right = self.parse_multiplicative()?;
            expr = Spanned::new(
                Expression::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }

        Ok(expr)
    }

    fn parse_multiplicative(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let mut expr = self.parse_unary()?;

        loop {
            let op = match self.current_token() {
                Some(Token::Star) => BinaryOp::Mul,
                Some(Token::Slash) => BinaryOp::Div,
                Some(Token::DoubleSlash) => BinaryOp::FloorDiv,
                Some(Token::Percent) => BinaryOp::Mod,
                _ => break,
            };
            let span = expr.span;
            self.consume();
            let right = self.parse_unary()?;
            expr = Spanned::new(
                Expression::Binary {
                    op,
                    left: Box::new(expr),
                    right: Box::new(right),
                },
                span,
            );
        }

        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let span = self.current_span();
        match self.current_token() {
            Some(Token::Plus) => {
                self.consume();
                let operand = self.parse_unary()?;
                Ok(Spanned::new(
                    Expression::Unary {
                        op: UnaryOp::Plus,
                        operand: Box::new(operand),
                    },
                    span,
                ))
            }
            Some(Token::Minus) => {
                if let Some(Token::IntLiteral(raw)) = self.peek_token(1) {
                    if raw == "9223372036854775808"
                        && self.peek_token(2) != Some(&Token::DoubleStar)
                    {
                        self.consume();
                        self.consume();
                        return Ok(Spanned::new(Expression::IntLiteral(i64::MIN), span));
                    }
                }
                self.consume();
                let operand = self.parse_unary()?;
                Ok(Spanned::new(
                    Expression::Unary {
                        op: UnaryOp::Minus,
                        operand: Box::new(operand),
                    },
                    span,
                ))
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let base = self.parse_postfix()?;
        let span = base.span;

        if self.current_token() == Some(&Token::DoubleStar) {
            self.consume();
            let exponent = self.parse_unary()?;
            return Ok(Spanned::new(
                Expression::Binary {
                    op: BinaryOp::Pow,
                    left: Box::new(base),
                    right: Box::new(exponent),
                },
                span,
            ));
        }

        Ok(base)
    }

    fn parse_postfix(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let mut expr = self.parse_primary()?;

        loop {
            let span = expr.span;
            if self.current_token() == Some(&Token::BracketOpen) {
                self.consume(); // '['
                expr = self.parse_subscript(expr, span)?;
            } else if self.current_token() == Some(&Token::Dot) {
                self.consume(); // '.'
                let Some(Token::Identifier(member)) = self.current_token() else {
                    return Err(self.error("Expected attribute or function name after '.'."));
                };
                let member_name = member.clone();
                self.consume();
                if self.current_token() == Some(&Token::ParenOpen) {
                    self.consume(); // '('
                    let args = self.parse_argument_list()?;
                    self.expect(
                        &Token::ParenClose,
                        &format!("Expected ')' after .{}() arguments.", member_name),
                    )?;
                    expr = Spanned::new(
                        Expression::MethodCall {
                            object: Box::new(expr),
                            method: member_name,
                            args,
                        },
                        span,
                    );
                } else {
                    expr = Spanned::new(
                        Expression::MemberAccess {
                            object: Box::new(expr),
                            member: member_name,
                        },
                        span,
                    );
                }
            } else {
                break;
            }
        }

        Ok(expr)
    }

    fn parse_subscript(
        &mut self,
        target: Spanned<Expression>,
        span: Option<Span>,
    ) -> Result<Spanned<Expression>, CompileError> {
        let start = if self.current_token() == Some(&Token::Colon) {
            None
        } else {
            let first = self.parse_expression()?;
            if self.current_token() != Some(&Token::Colon) {
                self.expect(&Token::BracketClose, "Expected ']' after index.")?;
                return Ok(Spanned::new(
                    Expression::Index {
                        target: Box::new(target),
                        index: Box::new(first),
                    },
                    span,
                ));
            }
            Some(Box::new(first))
        };

        self.consume(); // ':'
        let end = if matches!(
            self.current_token(),
            Some(Token::Colon | Token::BracketClose)
        ) {
            None
        } else {
            Some(Box::new(self.parse_expression()?))
        };

        let step = if self.current_token() == Some(&Token::Colon) {
            self.consume();
            if self.current_token() == Some(&Token::BracketClose) {
                None
            } else {
                Some(Box::new(self.parse_expression()?))
            }
        } else {
            None
        };

        self.expect(&Token::BracketClose, "Expected ']' after slice.")?;
        Ok(Spanned::new(
            Expression::Slice {
                target: Box::new(target),
                start,
                end,
                step,
            },
            span,
        ))
    }

    fn parse_primary(&mut self) -> Result<Spanned<Expression>, CompileError> {
        let span = self.current_span();
        match self.current_token() {
            Some(Token::StringLiteral(value)) => {
                let expr = Expression::StringLiteral(value.clone());
                self.consume();
                Ok(Spanned::new(expr, span))
            }
            Some(Token::IntLiteral(raw)) => {
                let raw_digits = raw.clone();
                self.consume();
                raw_digits
                    .parse::<i64>()
                    .map(|v| Spanned::new(Expression::IntLiteral(v), span))
                    .map_err(|_| {
                        CompileError::parse(
                            format!("Invalid integer literal '{}'.", raw_digits),
                            span,
                        )
                    })
            }
            Some(Token::FloatLiteral(raw)) => {
                let raw_float = raw.clone();
                self.consume();
                raw_float
                    .parse::<f64>()
                    .map(|v| Spanned::new(Expression::FloatLiteral(v), span))
                    .map_err(|_| {
                        CompileError::parse(
                            format!("Invalid float literal '{}'.", raw_float),
                            span,
                        )
                    })
            }
            Some(Token::BoolLiteral(value)) => {
                let expr = Expression::BoolLiteral(*value);
                self.consume();
                Ok(Spanned::new(expr, span))
            }
            Some(Token::NoneLiteral) => {
                self.consume();
                Ok(Spanned::new(Expression::NoneLiteral, span))
            }
            Some(Token::ParenOpen) => {
                self.consume();
                let expr = self.parse_expression()?;
                self.expect(&Token::ParenClose, "Expected ')' after expression.")?;
                Ok(expr)
            }
            Some(Token::BracketOpen) => {
                self.consume(); // '['
                let mut elements = Vec::new();
                while self.current_token() != Some(&Token::BracketClose) {
                    elements.push(self.parse_expression()?);
                    if self.current_token() == Some(&Token::Comma) {
                        self.consume();
                    } else {
                        break;
                    }
                }
                self.expect(&Token::BracketClose, "Expected ']' after list elements.")?;
                Ok(Spanned::new(Expression::ListLiteral(elements), span))
            }
            Some(Token::BraceOpen) => {
                self.consume(); // '{'
                let mut entries = Vec::new();
                while self.current_token() != Some(&Token::BraceClose) {
                    let key = self.parse_expression()?;
                    self.expect(&Token::Colon, "Expected ':' between dict key and value.")?;
                    let value = self.parse_expression()?;
                    entries.push((key, value));
                    if self.current_token() == Some(&Token::Comma) {
                        self.consume();
                    } else {
                        break;
                    }
                }
                self.expect(&Token::BraceClose, "Expected '}' after dict entries.")?;
                Ok(Spanned::new(Expression::DictLiteral(entries), span))
            }
            Some(Token::Identifier(name)) => {
                let ident = name.clone();
                self.consume();
                if self.current_token() == Some(&Token::ParenOpen) {
                    let call = self.parse_call(&ident, span)?;
                    Ok(Spanned::new(call, span))
                } else {
                    Ok(Spanned::new(Expression::Variable(ident), span))
                }
            }
            _ => Err(self.error(
                "Expected a literal, variable name, parenthesized expression, or function call.",
            )),
        }
    }

    fn parse_call(
        &mut self,
        name: &str,
        call_span: Option<Span>,
    ) -> Result<Expression, CompileError> {
        self.consume(); // '('
        let args = self.parse_argument_list()?;
        let close_msg = if let Some(func) = BuiltinFn::from_name(name) {
            format!("Expected ')' after {} argument.", func.as_str())
        } else {
            format!("Expected ')' after {}() arguments.", name)
        };
        self.expect(&Token::ParenClose, &close_msg)?;

        if let Some(func) = BuiltinFn::from_name(name) {
            Self::validate_arity(func, args.len(), call_span)?;
            Ok(Expression::BuiltinCall { func, args })
        } else {
            Ok(Expression::FunctionCall {
                name: name.to_string(),
                args,
            })
        }
    }

    fn validate_arity(
        func: BuiltinFn,
        count: usize,
        call_span: Option<Span>,
    ) -> Result<(), CompileError> {
        let valid = match func {
            BuiltinFn::Argsf => count == 0,
            BuiltinFn::Inputf
            | BuiltinFn::Intf
            | BuiltinFn::Floatf
            | BuiltinFn::Strf
            | BuiltinFn::Boolf => count <= 1,
            BuiltinFn::Typef
            | BuiltinFn::Absf
            | BuiltinFn::Lenf
            | BuiltinFn::Sortf
            | BuiltinFn::Trimf
            | BuiltinFn::Keysf
            | BuiltinFn::Valuesf
            | BuiltinFn::Upperf
            | BuiltinFn::Lowerf
            | BuiltinFn::Envf
            | BuiltinFn::Existsf
            | BuiltinFn::Readf
            | BuiltinFn::Ok
            | BuiltinFn::Err
            | BuiltinFn::IsOkf
            | BuiltinFn::IsErrf
            | BuiltinFn::UnwrapErrf
            | BuiltinFn::TryReadf
            | BuiltinFn::TryIntf => count == 1,
            BuiltinFn::Popf
            | BuiltinFn::Splitf
            | BuiltinFn::Unwrapf
            | BuiltinFn::UnwrapOkf => count == 1 || count == 2,
            BuiltinFn::Powf => count == 2 || count == 3,
            BuiltinFn::Replacef => count == 3,
            BuiltinFn::Appendf | BuiltinFn::Joinf | BuiltinFn::Getf | BuiltinFn::Writef => {
                count == 2
            }
            BuiltinFn::Minf | BuiltinFn::Maxf | BuiltinFn::Formatf => count >= 1,
        };

        if valid {
            return Ok(());
        }

        let expected = match func {
            BuiltinFn::Argsf => "0",
            BuiltinFn::Inputf
            | BuiltinFn::Intf
            | BuiltinFn::Floatf
            | BuiltinFn::Strf
            | BuiltinFn::Boolf => "0 or 1",
            BuiltinFn::Typef
            | BuiltinFn::Absf
            | BuiltinFn::Lenf
            | BuiltinFn::Sortf
            | BuiltinFn::Trimf
            | BuiltinFn::Keysf
            | BuiltinFn::Valuesf
            | BuiltinFn::Upperf
            | BuiltinFn::Lowerf
            | BuiltinFn::Envf
            | BuiltinFn::Existsf
            | BuiltinFn::Readf
            | BuiltinFn::Ok
            | BuiltinFn::Err
            | BuiltinFn::IsOkf
            | BuiltinFn::IsErrf
            | BuiltinFn::UnwrapErrf
            | BuiltinFn::TryReadf
            | BuiltinFn::TryIntf => "1",
            BuiltinFn::Popf
            | BuiltinFn::Splitf
            | BuiltinFn::Unwrapf
            | BuiltinFn::UnwrapOkf => "1 or 2",
            BuiltinFn::Powf => "2 or 3",
            BuiltinFn::Replacef => "3",
            BuiltinFn::Appendf | BuiltinFn::Joinf | BuiltinFn::Getf | BuiltinFn::Writef => "2",
            BuiltinFn::Minf | BuiltinFn::Maxf | BuiltinFn::Formatf => "at least 1",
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
