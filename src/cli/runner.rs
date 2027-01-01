use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use crate::cli::json::{format_check_ok, format_disasm_ok, format_error, format_run_ok};
use crate::cli::mapper::program_to_instructions;
use crate::cli::test_runner::run_tests_filtered;
use crate::compiler::adapters::wiring::build_compile_service::{
    build_compile_service, build_in_memory_compile_service,
};
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::compiler::helpers::dtos::{CompileFileRequest, CompileSourceRequest};
use crate::compiler::services::type_checker_service::ReplTypeEnv;
use crate::runtime::adapters::memory::output_writer::OutputBuffer;
use crate::runtime::adapters::wiring::build_execution_service::{
    build_buffered_cli_execution_service, build_buffered_execution_service_with_input,
    build_execution_service, build_execution_service_with_args,
};
use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::helpers::dtos::ExecuteProgramRequest;
use crate::runtime::services::bytecode_compiler::BytecodeCompiler;
use crate::runtime::services::execution_service::ExecutionService;
use crate::shared::errors::{DiagnosticMeta, MofoError};

pub const VERSION: &str = "Mofo Language 0.6.0";

/// Driving CLI adapter: handles flags, launches REPL when no file is given, or runs commands.
pub fn run_cli(args: &[String]) -> Result<(), MofoError> {
    let program_name = args.first().map(String::as_str).unwrap_or("mofo");
    let raw_args: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();

    if raw_args.is_empty() {
        return run_repl();
    }

    let first_non_json = raw_args.iter().copied().find(|a| *a != "--json");
    let is_builtin_subcommand = matches!(
        first_non_json,
        Some("check" | "test" | "disasm" | "--version" | "-V" | "--help" | "-h")
    );

    if is_builtin_subcommand || first_non_json.is_none() {
        let json_mode = raw_args.iter().any(|a| *a == "--json");
        let positional: Vec<&str> = raw_args
            .iter()
            .copied()
            .filter(|a| *a != "--json")
            .collect();

        if positional.is_empty() {
            return emit_cli_json_error(
                "repl",
                None,
                MofoError::CliUsage(
                    "--json is not supported in interactive REPL mode.".to_string(),
                ),
            );
        }

        if positional.len() == 1 && (positional[0] == "--version" || positional[0] == "-V") {
            if json_mode {
                println!("{{\"ok\":true,\"command\":\"version\",\"version\":\"{}\"}}", VERSION);
                return Ok(());
            }
            println!("{}", VERSION);
            return Ok(());
        }

        if positional.len() == 1 && (positional[0] == "--help" || positional[0] == "-h") {
            if json_mode {
                return emit_cli_json_error(
                    "help",
                    None,
                    MofoError::CliUsage("--json is not supported with --help.".to_string()),
                );
            }
            print_help(program_name);
            return Ok(());
        }

        return match positional.as_slice() {
            ["check", filename] => run_check(filename, json_mode),
            ["disasm", filename] => run_disasm(filename, json_mode),
            ["test", rest @ ..] => match parse_test_args(rest, program_name) {
                Ok((target, filter)) => run_test_command(target, filter, json_mode),
                Err(err) => {
                    if json_mode {
                        emit_cli_json_error("test", None, err)
                    } else {
                        Err(err)
                    }
                }
            },
            _ => {
                let err = MofoError::CliUsage(usage_string(program_name));
                if json_mode {
                    let cmd = positional.first().copied().unwrap_or("cli");
                    return emit_cli_json_error(cmd, None, err);
                }
                Err(err)
            }
        };
    }

    // Script execution: `<file.mofo> [script_args...]` (with optional leading `--json`, or `[file, "--json"]`).
    let mut json_mode = false;
    let mut idx = 0usize;
    while idx < raw_args.len() && raw_args[idx] == "--json" {
        json_mode = true;
        idx += 1;
    }

    let filename = raw_args[idx];
    if filename.starts_with('-') {
        let err = MofoError::CliUsage(usage_string(program_name));
        return if json_mode {
            emit_cli_json_error("cli", None, err)
        } else {
            Err(err)
        };
    }

    let mut script_args: Vec<String> = vec![filename.to_string()];
    let tail = &raw_args[idx + 1..];
    if !json_mode && tail == ["--json"] {
        json_mode = true;
    } else {
        script_args.extend(tail.iter().map(|s| (*s).to_string()));
    }

    run_file(filename, script_args, json_mode)
}

fn usage_string(program_name: &str) -> String {
    format!(
        "Usage: {} [--json] [<filename.mofo> [args...] | check <filename.mofo> | disasm <filename.mofo> | test [path] [--filter <substring>] | --version | --help]",
        program_name
    )
}

fn parse_test_args<'a>(
    rest: &[&'a str],
    program_name: &str,
) -> Result<(&'a str, Option<&'a str>), MofoError> {
    let mut target: Option<&'a str> = None;
    let mut filter: Option<&'a str> = None;
    let mut idx = 0usize;

    while idx < rest.len() {
        let arg = rest[idx];
        if arg == "--filter" {
            if filter.is_some() {
                return Err(MofoError::CliUsage(
                    "Duplicate '--filter' option specified.".to_string(),
                ));
            }
            let Some(pattern) = rest.get(idx + 1).copied() else {
                return Err(MofoError::CliUsage(
                    "Option '--filter' requires a non-empty substring.".to_string(),
                ));
            };
            if pattern.is_empty() {
                return Err(MofoError::CliUsage(
                    "Filter pattern for '--filter' cannot be empty.".to_string(),
                ));
            }
            filter = Some(pattern);
            idx += 2;
        } else if let Some(pattern) = arg.strip_prefix("--filter=") {
            if filter.is_some() {
                return Err(MofoError::CliUsage(
                    "Duplicate '--filter' option specified.".to_string(),
                ));
            }
            if pattern.is_empty() {
                return Err(MofoError::CliUsage(
                    "Filter pattern for '--filter' cannot be empty.".to_string(),
                ));
            }
            filter = Some(pattern);
            idx += 1;
        } else if arg.starts_with('-') {
            return Err(MofoError::CliUsage(usage_string(program_name)));
        } else if target.is_none() {
            target = Some(arg);
            idx += 1;
        } else {
            return Err(MofoError::CliUsage(usage_string(program_name)));
        }
    }

    Ok((target.unwrap_or("."), filter))
}

fn emit_cli_json_error(
    command: &str,
    file: Option<&str>,
    err: MofoError,
) -> Result<(), MofoError> {
    println!("{}", format_error(command, file, &err.diagnostic()));
    Err(MofoError::Reported)
}

fn run_file(filename: &str, script_args: Vec<String>, json_mode: bool) -> Result<(), MofoError> {
    if let Err(err) = validate_mofo_extension(filename) {
        return if json_mode {
            emit_cli_json_error("run", Some(filename), err)
        } else {
            Err(err)
        };
    }

    let compile_service = build_compile_service();
    let compiled = match compile_service
        .compile_file(CompileFileRequest {
            path: filename.to_string(),
        })
        .map_err(compile_error_to_mofo)
    {
        Ok(res) => res,
        Err(err) => {
            return if json_mode {
                emit_cli_json_error("run", Some(filename), err)
            } else {
                Err(err)
            };
        }
    };

    let instructions = program_to_instructions(compiled.program);

    if json_mode {
        let (mut execution_service, output_buffer) =
            build_buffered_cli_execution_service(script_args);
        if let Err(err) = execution_service
            .execute_program(ExecuteProgramRequest { instructions })
            .map_err(runtime_error_to_mofo)
        {
            return emit_cli_json_error("run", Some(filename), err);
        }
        println!("{}", format_run_ok(filename, &output_buffer.lines()));
        return Ok(());
    }

    let mut execution_service = build_execution_service_with_args(script_args);
    execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .map_err(runtime_error_to_mofo)?;

    println!("Execution completed.");
    Ok(())
}

fn run_test_command(target: &str, filter: Option<&str>, json_mode: bool) -> Result<(), MofoError> {
    match run_tests_filtered(target, filter, json_mode) {
        Ok(true) => Ok(()),
        Ok(false) => Err(MofoError::Reported),
        Err(err) => {
            if json_mode {
                emit_cli_json_error("test", Some(target), err)
            } else {
                Err(err)
            }
        }
    }
}

fn validate_mofo_extension(filename: &str) -> Result<(), MofoError> {
    if !filename.ends_with(".mofo") {
        return Err(MofoError::CliUsage(
            "Error: File must have a .mofo extension.".to_string(),
        ));
    }
    Ok(())
}

fn run_disasm(filename: &str, json_mode: bool) -> Result<(), MofoError> {
    if let Err(err) = validate_mofo_extension(filename) {
        return if json_mode {
            emit_cli_json_error("disasm", Some(filename), err)
        } else {
            Err(err)
        };
    }

    let compile_service = build_compile_service();
    let compiled = match compile_service
        .compile_file(CompileFileRequest {
            path: filename.to_string(),
        })
        .map_err(compile_error_to_mofo)
    {
        Ok(res) => res,
        Err(err) => {
            return if json_mode {
                emit_cli_json_error("disasm", Some(filename), err)
            } else {
                Err(err)
            };
        }
    };

    let instructions = program_to_instructions(compiled.program);
    let bytecode = match BytecodeCompiler::compile(&instructions).map_err(runtime_error_to_mofo) {
        Ok(prog) => prog,
        Err(err) => {
            return if json_mode {
                emit_cli_json_error("disasm", Some(filename), err)
            } else {
                Err(err)
            };
        }
    };

    if json_mode {
        let lines = bytecode.disassemble_lines();
        let consts: Vec<String> = bytecode.constants.iter().map(ToString::to_string).collect();
        println!("{}", format_disasm_ok(filename, &lines, &consts));
    } else {
        println!("{}", bytecode.disassemble());
    }
    Ok(())
}

fn run_check(filename: &str, json_mode: bool) -> Result<(), MofoError> {
    if let Err(err) = validate_mofo_extension(filename) {
        return if json_mode {
            emit_cli_json_error("check", Some(filename), err)
        } else {
            Err(err)
        };
    }

    let compile_service = build_compile_service();
    if let Err(err) = compile_service
        .compile_file(CompileFileRequest {
            path: filename.to_string(),
        })
        .map_err(compile_error_to_mofo)
    {
        return if json_mode {
            emit_cli_json_error("check", Some(filename), err)
        } else {
            Err(err)
        };
    }

    if json_mode {
        println!("{}", format_check_ok(filename));
    } else {
        println!("Check passed.");
    }
    Ok(())
}

/// Runs the interactive Mofo REPL against standard input/output/error streams.
pub fn run_repl() -> Result<(), MofoError> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    let mut execution_service = build_execution_service();

    run_repl_session(
        stdin.lock(),
        &mut stdout,
        &mut stderr,
        &mut execution_service,
    )
}

/// Runs an interactive REPL session with injectable streams and `ExecutionService` (for testing).
pub fn run_repl_session<R: BufRead, W: Write, E: Write>(
    mut reader: R,
    out: &mut W,
    err_out: &mut E,
    execution_service: &mut ExecutionService,
) -> Result<(), MofoError> {
    let compile_service = build_in_memory_compile_service(HashMap::new());
    let mut repl_type_env = ReplTypeEnv::new();

    writeln!(out, "{} (REPL)", VERSION).map_err(|e| MofoError::Io(e.to_string()))?;
    writeln!(out, "Type 'exit' or 'quit' (or press Ctrl+D) to exit.")
        .map_err(|e| MofoError::Io(e.to_string()))?;

    let mut buffer = String::new();
    let mut in_block = false;

    loop {
        let prompt = if buffer.is_empty() { ">>> " } else { "... " };
        write!(out, "{}", prompt).map_err(|e| MofoError::Io(e.to_string()))?;
        out.flush().map_err(|e| MofoError::Io(e.to_string()))?;

        let mut line = String::new();
        let bytes = reader
            .read_line(&mut line)
            .map_err(|e| MofoError::Io(e.to_string()))?;

        if bytes == 0 {
            if !buffer.trim().is_empty() {
                eval_repl_chunk(
                    &compile_service,
                    execution_service,
                    &mut repl_type_env,
                    &buffer,
                    err_out,
                );
            }
            writeln!(out).map_err(|e| MofoError::Io(e.to_string()))?;
            break;
        }

        let trimmed = line.trim();
        if buffer.is_empty() {
            if trimmed.is_empty() {
                continue;
            }
            if matches!(trimmed, "exit" | "quit" | "exit()" | "quit()") {
                break;
            }
        }

        buffer.push_str(&line);

        if in_block {
            if trimmed.is_empty() && analyze_repl_buffer(&buffer).bracket_depth <= 0 {
                in_block = false;
                eval_repl_chunk(
                    &compile_service,
                    execution_service,
                    &mut repl_type_env,
                    &buffer,
                    err_out,
                );
                buffer.clear();
            }
            continue;
        }

        let state = analyze_repl_buffer(&buffer);
        if state.bracket_depth > 0 || state.starts_block {
            in_block = state.starts_block;
            continue;
        }

        eval_repl_chunk(
            &compile_service,
            execution_service,
            &mut repl_type_env,
            &buffer,
            err_out,
        );
        buffer.clear();
    }

    Ok(())
}

/// Compiles and executes raw source text using in-memory adapters, returning captured output lines.
pub fn run_source_captured(source: &str) -> Result<Vec<String>, MofoError> {
    Ok(run_source_with_input(source, Vec::new())?.lines())
}

/// Compiles and executes raw source text with pre-seeded input lines, returning full output buffer.
pub fn run_source_with_input(source: &str, inputs: Vec<String>) -> Result<OutputBuffer, MofoError> {
    let compile_service = build_in_memory_compile_service(HashMap::new());
    let compiled = compile_service
        .compile_source(CompileSourceRequest {
            source: source.to_string(),
        })
        .map_err(compile_error_to_mofo)?;

    let instructions = program_to_instructions(compiled.program);
    let (mut execution_service, output_buffer) =
        build_buffered_execution_service_with_input(inputs);
    execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .map_err(runtime_error_to_mofo)?;

    Ok(output_buffer)
}

fn eval_repl_chunk<E: Write>(
    compile_service: &crate::compiler::services::compile_service::CompileService,
    execution_service: &mut ExecutionService,
    repl_type_env: &mut ReplTypeEnv,
    source: &str,
    err_out: &mut E,
) {
    match compile_service.compile_repl_source_checked(
        CompileSourceRequest {
            source: source.to_string(),
        },
        repl_type_env,
    ) {
        Ok((compiled, next_type_env)) => {
            let instructions = program_to_instructions(compiled.program);
            if let Err(err) = execution_service.execute_program_repl(ExecuteProgramRequest {
                instructions,
            }) {
                let _ = writeln!(err_out, "{}", runtime_error_to_mofo(err).format_human());
            } else {
                *repl_type_env = next_type_env;
            }
        }
        Err(err) => {
            let _ = writeln!(err_out, "{}", compile_error_to_mofo(err));
        }
    }
}

fn print_help(program_name: &str) {
    println!("{}", VERSION);
    println!("Usage:");
    println!("  {}                         Start interactive REPL", program_name);
    println!("  {} [--json] <file.mofo>    Run a .mofo source file", program_name);
    println!(
        "  {} [--json] check <file.mofo>   Type-check a .mofo file without running it",
        program_name
    );
    println!(
        "  {} [--json] disasm <file.mofo>  Disassemble flat stack bytecode for a .mofo file",
        program_name
    );
    println!(
        "  {} [--json] test [path] [--filter <substring>]",
        program_name
    );
    println!("                                 Run matching `def test_*():` functions");
    println!("  {} --version, -V           Print version information", program_name);
    println!("  {} --help, -h              Print this help message", program_name);
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ReplBufferState {
    bracket_depth: i32,
    starts_block: bool,
}

fn analyze_repl_buffer(buffer: &str) -> ReplBufferState {
    let mut bracket_depth: i32 = 0;
    let mut last_char: Option<char> = None;

    for line in buffer.lines() {
        let mut in_string = false;
        let mut escaped = false;
        for ch in line.chars() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '#' {
                break;
            }
            if ch == '"' {
                in_string = true;
                last_char = Some('"');
                continue;
            }
            match ch {
                '(' | '[' | '{' => bracket_depth += 1,
                ')' | ']' | '}' => bracket_depth -= 1,
                _ => {}
            }
            if !ch.is_whitespace() {
                last_char = Some(ch);
            }
        }
    }

    ReplBufferState {
        bracket_depth,
        starts_block: bracket_depth <= 0 && last_char == Some(':'),
    }
}

pub(crate) fn compile_error_to_mofo(err: CompileError) -> MofoError {
    if let CompileError::SourceRead(msg) = err {
        return MofoError::Io(msg);
    }
    let display = err.to_string();
    let (stage, error_type, span, detail) = err.diagnostic();
    MofoError::Structured {
        display,
        meta: DiagnosticMeta {
            stage,
            error_type,
            line: span.map(|s| s.line),
            column: span.map(|s| s.column),
            detail,
            traceback: Vec::new(),
        },
    }
}

pub(crate) fn runtime_error_to_mofo(err: RuntimeError) -> MofoError {
    let display = format!("Execution Error: {}", err);
    let error_type = err.error_type();
    let span = err.span();
    let traceback = err.traceback().to_vec();
    let detail = err.to_string();
    MofoError::Structured {
        display,
        meta: DiagnosticMeta {
            stage: "runtime",
            error_type,
            line: span.map(|s| s.line),
            column: span.map(|s| s.column),
            detail,
            traceback,
        },
    }
}
