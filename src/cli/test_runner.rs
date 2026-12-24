use std::fs;
use std::path::{Path, PathBuf};

use crate::cli::json::{format_test_summary, TestCaseReport, TestFileErrorReport};
use crate::cli::mapper::program_to_instructions;
use crate::cli::runner::{compile_error_to_mofo, runtime_error_to_mofo};
use crate::compiler::adapters::wiring::build_compile_service::build_compile_service;
use crate::compiler::domain::entities::ast::ASTNode;
use crate::compiler::domain::entities::token::Span;
use crate::compiler::helpers::dtos::CompileFileRequest;
use crate::runtime::adapters::wiring::build_execution_service::build_buffered_execution_service;
use crate::runtime::helpers::dtos::ExecuteProgramRequest;
use crate::shared::errors::{DiagnosticMeta, MofoError};

struct DiscoveredTest {
    name: String,
    param_count: usize,
    has_return_type: bool,
    span: Option<Span>,
}

/// Discovers `.mofo` files under `target`, runs every top-level `def test_*():` function
/// in an isolated runtime sandbox, prints human or JSON results, and returns `true` iff all pass.
pub fn run_tests(target: &str, json_mode: bool) -> Result<bool, MofoError> {
    let files = discover_mofo_files(Path::new(target))?;
    let compile_service = build_compile_service();

    let mut test_reports: Vec<TestCaseReport> = Vec::new();
    let mut file_errors: Vec<TestFileErrorReport> = Vec::new();

    for file_path in files {
        let file_label = file_path.to_string_lossy().into_owned();
        let compiled = match compile_service.compile_file(CompileFileRequest {
            path: file_label.clone(),
        }) {
            Ok(res) => res,
            Err(err) => {
                file_errors.push(TestFileErrorReport {
                    file: file_label,
                    error: compile_error_to_mofo(err).diagnostic(),
                });
                continue;
            }
        };

        let discovered = collect_test_functions(&compiled.program.statements);
        if discovered.is_empty() {
            continue;
        }

        let instructions = program_to_instructions(compiled.program);
        for test_fn in discovered {
            let report = execute_single_test(&file_label, &test_fn, &instructions);
            test_reports.push(report);
        }
    }

    let total = test_reports.len();
    let passed = test_reports.iter().filter(|t| t.passed).count();
    let failed = total - passed;
    let all_ok = failed == 0 && file_errors.is_empty();

    if json_mode {
        println!(
            "{}",
            format_test_summary(target, total, passed, failed, &test_reports, &file_errors)
        );
    } else {
        print_human_summary(&test_reports, &file_errors, total, passed, failed);
    }

    Ok(all_ok)
}

fn discover_mofo_files(target: &Path) -> Result<Vec<PathBuf>, MofoError> {
    if !target.exists() {
        return Err(MofoError::Io(format!(
            "Test path '{}' does not exist.",
            target.display()
        )));
    }

    if target.is_file() {
        if target.extension().and_then(|e| e.to_str()) != Some("mofo") {
            return Err(MofoError::CliUsage(
                "Error: Test target file must have a .mofo extension.".to_string(),
            ));
        }
        return Ok(vec![target.to_path_buf()]);
    }

    let mut files = Vec::new();
    collect_mofo_files_recursive(target, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_mofo_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), MofoError> {
    let entries = fs::read_dir(dir).map_err(|e| MofoError::Io(e.to_string()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| MofoError::Io(e.to_string()))?;
        paths.push(entry.path());
    }
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if should_skip_dir(name) {
                continue;
            }
            collect_mofo_files_recursive(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("mofo") {
            out.push(path);
        }
    }

    Ok(())
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules" | "dist" | "build")
}

fn collect_test_functions(
    statements: &[crate::compiler::domain::entities::ast::Spanned<ASTNode>],
) -> Vec<DiscoveredTest> {
    let mut tests = Vec::new();
    for stmt in statements {
        if let ASTNode::FunctionDef {
            name,
            params,
            return_type,
            ..
        } = &stmt.node
        {
            if name.starts_with("test_") {
                tests.push(DiscoveredTest {
                    name: name.clone(),
                    param_count: params.len(),
                    has_return_type: return_type.is_some(),
                    span: stmt.span,
                });
            }
        }
    }
    tests
}

fn execute_single_test(
    file_label: &str,
    test_fn: &DiscoveredTest,
    instructions: &[crate::runtime::domain::entities::instruction::Instruction],
) -> TestCaseReport {
    if test_fn.param_count > 0 || test_fn.has_return_type {
        return TestCaseReport {
            file: file_label.to_string(),
            name: test_fn.name.clone(),
            passed: false,
            error: Some(DiagnosticMeta {
                stage: "test",
                error_type: "InvalidTestSignature",
                line: test_fn.span.map(|s| s.line),
                column: test_fn.span.map(|s| s.column),
                detail: format!(
                    "Test function '{}()' must take 0 parameters and declare no return type.",
                    test_fn.name
                ),
            }),
        };
    }

    let (mut execution_service, _output_buffer) = build_buffered_execution_service();

    if let Err(err) = execution_service.execute_program(ExecuteProgramRequest {
        instructions: instructions.to_vec(),
    }) {
        return TestCaseReport {
            file: file_label.to_string(),
            name: test_fn.name.clone(),
            passed: false,
            error: Some(runtime_error_to_mofo(err).diagnostic()),
        };
    }

    match execution_service.invoke_function(&test_fn.name) {
        Ok(()) => TestCaseReport {
            file: file_label.to_string(),
            name: test_fn.name.clone(),
            passed: true,
            error: None,
        },
        Err(err) => TestCaseReport {
            file: file_label.to_string(),
            name: test_fn.name.clone(),
            passed: false,
            error: Some(runtime_error_to_mofo(err).diagnostic()),
        },
    }
}

fn print_human_summary(
    tests: &[TestCaseReport],
    file_errors: &[TestFileErrorReport],
    total: usize,
    passed: usize,
    failed: usize,
) {
    for err in file_errors {
        println!(
            "FAIL {} [{}]: {}",
            err.file, err.error.error_type, err.error.detail
        );
    }

    for case in tests {
        if case.passed {
            println!("PASS {}::{}", case.file, case.name);
        } else if let Some(err) = &case.error {
            println!(
                "FAIL {}::{} [{}]: {}",
                case.file, case.name, err.error_type, err.detail
            );
        } else {
            println!("FAIL {}::{}", case.file, case.name);
        }
    }

    if file_errors.is_empty() {
        println!(
            "Test summary: {} passed, {} failed, {} total.",
            passed, failed, total
        );
    } else {
        println!(
            "Test summary: {} passed, {} failed, {} total ({} file error(s)).",
            passed,
            failed,
            total,
            file_errors.len()
        );
    }
}
