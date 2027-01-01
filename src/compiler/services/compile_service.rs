use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::compiler::helpers::dtos::{CompileFileRequest, CompileResult, CompileSourceRequest};
use crate::compiler::ports::source_reader::SourceReader;
use crate::compiler::services::lexer_service::LexerService;
use crate::compiler::services::module_linker::ModuleLinker;
use crate::compiler::services::parser_service::ParserService;
use crate::compiler::services::type_checker_service::{ReplTypeEnv, TypeCheckerService};

/// Application service orchestrating source loading, lexing, parsing, module linking, and type checking.
pub struct CompileService {
    source_reader: Box<dyn SourceReader>,
    lexer: LexerService,
    parser: ParserService,
    type_checker: TypeCheckerService,
}

impl CompileService {
    pub fn new(source_reader: Box<dyn SourceReader>) -> Self {
        Self {
            source_reader,
            lexer: LexerService::new(),
            parser: ParserService::new(),
            type_checker: TypeCheckerService::new(),
        }
    }

    /// Reads source code via the `SourceReader` port, resolves imports, and compiles into an AST `Program`.
    pub fn compile_file(&self, request: CompileFileRequest) -> Result<CompileResult, CompileError> {
        let source = self.source_reader.read_source(&request.path)?;
        self.compile_with_base(Some(&request.path), &source)
    }

    /// Compiles and statically type-checks raw Mofo source text into an AST `Program`.
    pub fn compile_source(
        &self,
        request: CompileSourceRequest,
    ) -> Result<CompileResult, CompileError> {
        self.compile_with_base(None, &request.source)
    }

    fn compile_with_base(
        &self,
        entry_path: Option<&str>,
        source: &str,
    ) -> Result<CompileResult, CompileError> {
        let tokens = self.lexer.tokenize_spanned(source)?;
        let raw_program = self.parser.parse_spanned_program(&tokens)?;
        let linker = ModuleLinker::new(self.source_reader.as_ref(), &self.lexer, &self.parser);
        let program = linker.link_program(entry_path, raw_program)?;
        self.type_checker.check_program(&program)?;
        Ok(CompileResult { program })
    }

    /// Compiles a single REPL entry, allowing bare expressions without whole-program symbol state.
    pub fn compile_repl_source(
        &self,
        request: CompileSourceRequest,
    ) -> Result<CompileResult, CompileError> {
        let tokens = self.lexer.tokenize_spanned(&request.source)?;
        let program = self.parser.parse_repl_spanned(&tokens)?;
        Ok(CompileResult { program })
    }

    /// Compiles and statically type-checks a REPL chunk against a persistent `ReplTypeEnv`.
    /// Returns the updated environment snapshot so callers commit it only after successful execution.
    pub fn compile_repl_source_checked(
        &self,
        request: CompileSourceRequest,
        env: &ReplTypeEnv,
    ) -> Result<(CompileResult, ReplTypeEnv), CompileError> {
        let tokens = self.lexer.tokenize_spanned(&request.source)?;
        let program = self.parser.parse_repl_spanned(&tokens)?;
        let next_env = env.check_chunk(&program)?;
        Ok((CompileResult { program }, next_env))
    }
}
