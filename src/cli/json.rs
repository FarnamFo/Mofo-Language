use crate::shared::errors::DiagnosticMeta;

/// Single executed (or signature-invalid) `test_*` case result for JSON reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestCaseReport {
    pub file: String,
    pub name: String,
    pub passed: bool,
    pub error: Option<DiagnosticMeta>,
}

/// File-level compile error encountered while preparing tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestFileErrorReport {
    pub file: String,
    pub error: DiagnosticMeta,
}

/// Escapes a Rust string into a valid JSON string content (without surrounding quotes).
pub fn escape_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn json_str(value: &str) -> String {
    format!("\"{}\"", escape_json(value))
}

fn json_opt_str(value: Option<&str>) -> String {
    match value {
        Some(v) => json_str(v),
        None => "null".to_string(),
    }
}

fn json_opt_usize(value: Option<usize>) -> String {
    match value {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    }
}

fn format_traceback(meta: &DiagnosticMeta) -> String {
    let encoded: Vec<String> = meta
        .traceback
        .iter()
        .map(|frame| {
            format!(
                "{{\"name\":{},\"line\":{},\"column\":{}}}",
                json_str(&frame.name),
                json_opt_usize(frame.line),
                json_opt_usize(frame.column)
            )
        })
        .collect();
    format!("[{}]", encoded.join(","))
}

fn format_diagnostic_fields(meta: &DiagnosticMeta) -> String {
    format!(
        "\"stage\":{},\"error_type\":{},\"line\":{},\"column\":{},\"message\":{},\"traceback\":{}",
        json_str(meta.stage),
        json_str(meta.error_type),
        json_opt_usize(meta.line),
        json_opt_usize(meta.column),
        json_str(&meta.detail),
        format_traceback(meta)
    )
}

fn format_diagnostic_object(meta: &DiagnosticMeta) -> String {
    format!("{{{}}}", format_diagnostic_fields(meta))
}

/// Formats a successful `mofo --json check <file>` response.
pub fn format_check_ok(file: &str) -> String {
    format!(
        "{{\"ok\":true,\"command\":\"check\",\"file\":{}}}",
        json_str(file)
    )
}

/// Formats a successful `mofo --json disasm <file>` response with flat bytecode lines and constants.
pub fn format_disasm_ok(file: &str, instructions: &[String], constants: &[String]) -> String {
    let encoded_instr: Vec<String> = instructions.iter().map(|line| json_str(line)).collect();
    let encoded_consts: Vec<String> = constants.iter().map(|c| json_str(c)).collect();
    format!(
        "{{\"ok\":true,\"command\":\"disasm\",\"file\":{},\"instructions\":[{}],\"constants\":[{}]}}",
        json_str(file),
        encoded_instr.join(","),
        encoded_consts.join(",")
    )
}

/// Formats a successful `mofo --json <file>` execution response with captured stdout lines.
pub fn format_run_ok(file: &str, output: &[String]) -> String {
    let encoded_lines: Vec<String> = output.iter().map(|line| json_str(line)).collect();
    format!(
        "{{\"ok\":true,\"command\":\"run\",\"file\":{},\"output\":[{}]}}",
        json_str(file),
        encoded_lines.join(",")
    )
}

/// Formats a failing CLI, compile, or runtime diagnostic as a single-line JSON object.
pub fn format_error(command: &str, file: Option<&str>, meta: &DiagnosticMeta) -> String {
    format!(
        "{{\"ok\":false,\"command\":{},\"file\":{},{}}}",
        json_str(command),
        json_opt_str(file),
        format_diagnostic_fields(meta)
    )
}

/// Formats the complete `mofo --json test [path] [--filter <substring>]` report.
pub fn format_test_summary(
    target: &str,
    filter: Option<&str>,
    filtered_out: usize,
    total: usize,
    passed: usize,
    failed: usize,
    tests: &[TestCaseReport],
    file_errors: &[TestFileErrorReport],
) -> String {
    let ok = failed == 0 && file_errors.is_empty();

    let encoded_file_errors: Vec<String> = file_errors
        .iter()
        .map(|entry| {
            format!(
                "{{\"file\":{},\"error\":{}}}",
                json_str(&entry.file),
                format_diagnostic_object(&entry.error)
            )
        })
        .collect();

    let encoded_tests: Vec<String> = tests
        .iter()
        .map(|case| {
            let err_json = match &case.error {
                Some(meta) => format_diagnostic_object(meta),
                None => "null".to_string(),
            };
            format!(
                "{{\"file\":{},\"name\":{},\"passed\":{},\"error\":{}}}",
                json_str(&case.file),
                json_str(&case.name),
                case.passed,
                err_json
            )
        })
        .collect();

    format!(
        "{{\"ok\":{},\"command\":\"test\",\"target\":{},\"summary\":{{\"total\":{},\"passed\":{},\"failed\":{}}},\"filter\":{},\"filtered_out\":{},\"file_errors\":[{}],\"tests\":[{}]}}",
        ok,
        json_str(target),
        total,
        passed,
        failed,
        json_opt_str(filter),
        filtered_out,
        encoded_file_errors.join(","),
        encoded_tests.join(",")
    )
}
