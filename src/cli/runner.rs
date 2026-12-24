use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use crate::cli::mapper::program_to_instructions;
use crate::compiler::adapters::wiring::build_compile_service::{
    build_compile_service, build_in_memory_compile_service,
};
use crate::compiler::domain::exceptions::compile_error::CompileError;
use crate::compiler::helpers::dtos::{CompileFileRequest, CompileSourceRequest};
use crate::runtime::adapters::memory::output_writer::OutputBuffer;
use crate::runtime::adapters::wiring::build_execution_service::{
    build_buffered_execution_service_with_input, build_execution_service,
};
use crate::runtime::helpers::dtos::ExecuteProgramRequest;
use crate::runtime::services::execution_service::ExecutionService;
use crate::shared::errors::MofoError;

pub const VERSION: &str = "Mofo Language 0.4.0";

/// Driving CLI adapter: handles flags, launches REPL when no file is given, or runs a `.mofo` file.
pub fn run_cli(args: &[String]) -> Result<(), MofoError> {
    if args.len() == 1 {
        return run_repl();
    }

    if args.len() == 2 && (args[1] == "--version" || args[1] == "-V") {
        println!("{}", VERSION);
        return Ok(());
    }

    if args.len() == 2 && (args[1] == "--help" || args[1] == "-h") {
        let program_name = args.first().map(String::as_str).unwrap_or("mofo");
        print_help(program_name);
        return Ok(());
    }

    if args.len() == 3 && args[1] == "check" {
        return run_check(&args[2]);
    }

    if args.len() != 2 {
        let program_name = args.first().map(String::as_str).unwrap_or("mofo");
        return Err(MofoError::CliUsage(format!(
            "Usage: {} [<filename.mofo> | check <filename.mofo> | --version | --help]",
            program_name
        )));
    }

    let filename = &args[1];
    validate_mofo_extension(filename)?;

    let compile_service = build_compile_service();
    let compiled = compile_service
        .compile_file(CompileFileRequest {
            path: filename.clone(),
        })
        .map_err(map_compile_error)?;

    let instructions = program_to_instructions(compiled.program);
    let mut execution_service = build_execution_service();
    execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .map_err(|err| MofoError::Runtime(err.to_string()))?;

    println!("Execution completed.");
    Ok(())
}

fn validate_mofo_extension(filename: &str) -> Result<(), MofoError> {
    if !filename.ends_with(".mofo") {
        return Err(MofoError::CliUsage(
            "Error: File must have a .mofo extension.".to_string(),
        ));
    }
    Ok(())
}

fn run_check(filename: &str) -> Result<(), MofoError> {
    validate_mofo_extension(filename)?;
    let compile_service = build_compile_service();
    compile_service
        .compile_file(CompileFileRequest {
            path: filename.to_string(),
        })
        .map_err(map_compile_error)?;
    println!("Check passed.");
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
                eval_repl_chunk(&compile_service, execution_service, &buffer, err_out);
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
            if trimmed.is_empty() && analyze_repl_buffer(&buffer).0 <= 0 {
                in_block = false;
                eval_repl_chunk(&compile_service, execution_service, &buffer, err_out);
                buffer.clear();
            }
            continue;
        }

        let (paren_depth, last_char) = analyze_repl_buffer(&buffer);
        if paren_depth > 0 || last_char == Some(':') {
            in_block = last_char == Some(':');
            continue;
        }

        eval_repl_chunk(&compile_service, execution_service, &buffer, err_out);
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
        .map_err(map_compile_error)?;

    let instructions = program_to_instructions(compiled.program);
    let (mut execution_service, output_buffer) =
        build_buffered_execution_service_with_input(inputs);
    execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .map_err(|err| MofoError::Runtime(err.to_string()))?;

    Ok(output_buffer)
}

fn eval_repl_chunk<E: Write>(
    compile_service: &crate::compiler::services::compile_service::CompileService,
    execution_service: &mut ExecutionService,
    source: &str,
    err_out: &mut E,
) {
    match compile_service.compile_repl_source(CompileSourceRequest {
        source: source.to_string(),
    }) {
        Ok(compiled) => {
            let instructions = program_to_instructions(compiled.program);
            if let Err(err) = execution_service.execute_program_repl(ExecuteProgramRequest {
                instructions,
            }) {
                let _ = writeln!(err_out, "Execution Error: {}", err);
            }
        }
        Err(err) => {
            let _ = writeln!(err_out, "{}", map_compile_error(err));
        }
    }
}

fn print_help(program_name: &str) {
    println!("{}", VERSION);
    println!("Usage:");
    println!("  {}                  Start interactive REPL", program_name);
    println!("  {} <file.mofo>      Run a .mofo source file", program_name);
    println!(
        "  {} check <file.mofo>  Type-check a .mofo file without running it",
        program_name
    );
    println!("  {} --version, -V    Print version information", program_name);
    println!("  {} --help, -h       Print this help message", program_name);
}

fn analyze_repl_buffer(buffer: &str) -> (i32, Option<char>) {
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut last_char: Option<char> = None;

    for line in buffer.lines() {
        for ch in line.chars() {
            if in_string {
                if ch == '"' {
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
            if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                depth -= 1;
            }
            if !ch.is_whitespace() {
                last_char = Some(ch);
            }
        }
    }

    (depth, last_char)
}

fn map_compile_error(err: CompileError) -> MofoError {
    match err {
        CompileError::SourceRead(msg) => MofoError::Io(msg),
        other => MofoError::Compile(other.to_string()),
    }
}
