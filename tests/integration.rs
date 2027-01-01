use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::process::{Command, Stdio};

use mofo_language::cli::json::escape_json;
use mofo_language::cli::mapper::program_to_instructions;
use mofo_language::cli::runner::{run_repl_session, run_source_captured, run_source_with_input};
use mofo_language::compiler::adapters::wiring::build_compile_service::build_in_memory_compile_service;
use mofo_language::compiler::domain::entities::token::Token;
use mofo_language::compiler::domain::exceptions::compile_error::CompileError;
use mofo_language::compiler::helpers::dtos::CompileFileRequest;
use mofo_language::compiler::services::lexer_service::LexerService;
use mofo_language::compiler::services::parser_service::ParserService;
use mofo_language::runtime::adapters::wiring::build_execution_service::build_buffered_execution_service;
use mofo_language::runtime::domain::enums::ExecutionStatus;
use mofo_language::runtime::domain::exceptions::runtime_error::RuntimeError;
use mofo_language::runtime::helpers::dtos::ExecuteProgramRequest;

#[test]
fn test_lexer_with_underscored_variables() {
    let input = "_my_var: str = \"Hello, Variable!\"";
    let lexer = LexerService::new();

    let tokens = lexer.tokenize(input).expect("lexing should succeed");

    assert_eq!(
        tokens,
        vec![
            Token::Identifier("_my_var".to_string()),
            Token::Colon,
            Token::Type("str".to_string()),
            Token::Assign,
            Token::StringLiteral("Hello, Variable!".to_string()),
            Token::Eof,
        ]
    );
}

#[test]
fn test_lexer_utf8_strings_and_errors() {
    let lexer = LexerService::new();

    let tokens = lexer
        .tokenize("greeting: str = \"سلام 🚀\"")
        .expect("UTF-8 string literal should lex cleanly");
    assert_eq!(
        tokens,
        vec![
            Token::Identifier("greeting".to_string()),
            Token::Colon,
            Token::Type("str".to_string()),
            Token::Assign,
            Token::StringLiteral("سلام 🚀".to_string()),
            Token::Eof,
        ]
    );

    assert!(matches!(
        lexer.tokenize("x: str = \"unterminated"),
        Err(CompileError::UnterminatedString { .. })
    ));

    assert!(matches!(
        lexer.tokenize("x: str = @"),
        Err(CompileError::UnexpectedCharacter { ch: '@', .. })
    ));

    assert!(matches!(
        lexer.tokenize("x: int = 123abc"),
        Err(CompileError::UnexpectedCharacter { ch: 'a', .. })
    ));
}

#[test]
fn test_interpreter_with_underscored_variables() {
    let source = "_my_var: str = \"Hello, Variable!\"\nprintf(_my_var)";
    let output = run_source_captured(source).expect("program should execute");

    assert_eq!(output, vec!["Hello, Variable!".to_string()]);
}

#[test]
fn test_in_memory_compile_and_execute_pipeline() {
    let mut files = HashMap::new();
    files.insert(
        "virtual.mofo".to_string(),
        "msg: str = \"Hexagonal Mofo\"\nprintf(msg)\nprintf(\"Done\")".to_string(),
    );

    let compile_service = build_in_memory_compile_service(files);
    let compiled = compile_service
        .compile_file(CompileFileRequest {
            path: "virtual.mofo".to_string(),
        })
        .expect("in-memory compile should succeed");

    let instructions = program_to_instructions(compiled.program);
    let (mut execution_service, buffer) = build_buffered_execution_service();
    let report = execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .expect("execution should succeed");

    assert_eq!(report.status, ExecutionStatus::Completed);
    assert_eq!(report.executed_instructions, 3);
    assert_eq!(buffer.lines(), vec!["Hexagonal Mofo", "Done"]);
}

#[test]
fn test_parse_error_on_malformed_declaration() {
    let lexer = LexerService::new();
    let parser = ParserService::new();

    let tokens = lexer
        .tokenize("_my_var : = \"Hello\"")
        .expect("tokens should lex");
    let err = parser
        .parse_program(&tokens)
        .expect_err("declaration without type name must fail to parse");

    assert_eq!(err, CompileError::parse("Expected a type after ':'.", None));
}

#[test]
fn test_runtime_error_on_undefined_variable() {
    let lexer = LexerService::new();
    let parser = ParserService::new();

    let tokens = lexer.tokenize("printf(missing)").unwrap();
    let program = parser.parse_program(&tokens).unwrap();
    let instructions = program_to_instructions(program);

    let (mut execution_service, _) = build_buffered_execution_service();
    let err = execution_service
        .execute_program(ExecuteProgramRequest { instructions })
        .expect_err("printing undefined variable must fail");

    assert_eq!(err, RuntimeError::UndefinedVariable("missing".to_string()));
}

#[test]
fn test_cli_binary_exit_codes_and_examples() {
    let bin = env!("CARGO_BIN_EXE_mofo");

    let version = Command::new(bin).arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        "Mofo Language 0.6.0"
    );

    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Start interactive REPL"));

    let dir = TempTestDir::new("cli_exit_codes");
    let valid_file = dir.write(
        "variable_test.mofo",
        "my_var: str = \"Hello, Variable!\"\nprintf(my_var)\n",
    );

    let valid = Command::new(bin).arg(&valid_file).output().unwrap();
    assert!(valid.status.success());
    assert_eq!(
        String::from_utf8_lossy(&valid.stdout),
        "Hello, Variable!\nExecution completed.\n"
    );

    let bad_ext = Command::new(bin).arg("README.md").output().unwrap();
    assert!(!bad_ext.status.success());
    assert!(String::from_utf8_lossy(&bad_ext.stderr).contains(".mofo extension"));

    let missing_file = Command::new(bin).arg("does_not_exist.mofo").output().unwrap();
    assert!(!missing_file.status.success());
    assert!(String::from_utf8_lossy(&missing_file.stderr).contains("Error reading file"));
}

#[test]
fn test_inputf_with_prompt_and_assignment() {
    let source = "name: str = inputf(\"Name: \")\nprintf(name)";
    let output = run_source_with_input(source, vec!["Alice\n".to_string()])
        .expect("inputf with prompt should succeed");

    assert_eq!(output.lines(), vec!["Alice"]);
    assert_eq!(output.raw(), "Name: Alice\n");
}

#[test]
fn test_inputf_without_prompt_variable_prompt_and_standalone() {
    let source = "\
prompt: str = \"Age: \"
age: str = inputf(prompt)
printf(inputf())
inputf(\"Press enter...\")
printf(age)";

    let output = run_source_with_input(
        source,
        vec![
            "25\r\n".to_string(),
            "inline-input\n".to_string(),
            "".to_string(),
        ],
    )
    .expect("all inputf forms should succeed");

    assert_eq!(output.lines(), vec!["inline-input", "25"]);
    assert_eq!(output.raw(), "Age: inline-input\nPress enter...25\n");
}

#[test]
fn test_inputf_eof_returns_runtime_error() {
    let err = run_source_with_input("x: str = inputf()", Vec::new())
        .expect_err("EOF on empty input must fail");

    assert_eq!(
        err.to_string(),
        "Execution Error: Input error: EOF when reading a line"
    );
}

#[test]
fn test_cli_binary_inputf_stdin_piping() {
    let bin = env!("CARGO_BIN_EXE_mofo");
    let dir = TempTestDir::new("cli_inputf_piping");
    let input_file = dir.write(
        "input_test.mofo",
        "name: str = inputf(\"Enter your name: \")\nprintf(name)\n",
    );

    let mut child = Command::new(bin)
        .arg(&input_file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn mofo");

    {
        let stdin = child.stdin.as_mut().expect("failed to open stdin");
        stdin
            .write_all(b"Mohmd\r\n")
            .expect("failed to write stdin");
    }

    let output = child.wait_with_output().expect("failed waiting on mofo");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Enter your name: Mohmd\nExecution completed.\n"
    );
}

#[test]
fn test_int_type_declarations_and_printing() {
    let source = "\
count: int = 42
negative: int = -7
copied: int = count
printf(count)
printf(negative)
printf(copied)
printf(100)
printf(-1)";

    let output = run_source_captured(source).expect("int program should execute");
    assert_eq!(output, vec!["42", "-7", "42", "100", "-1"]);
}

#[test]
fn test_int_type_mismatch_errors() {
    let err_str_to_int = run_source_captured("age: int = \"25\"")
        .expect_err("assigning str to int must fail");
    assert_eq!(
        err_str_to_int.to_string(),
        "Type Error at 1:12: Type mismatch for variable 'age': expected 'int', got 'str'."
    );

    let err_int_to_str = run_source_captured("name: str = 25")
        .expect_err("assigning int to str must fail");
    assert_eq!(
        err_int_to_str.to_string(),
        "Type Error at 1:13: Type mismatch for variable 'name': expected 'str', got 'int'."
    );

    let err_inputf_to_int = run_source_with_input("age: int = inputf()", vec!["25".to_string()])
        .expect_err("assigning inputf() str result to int must fail");
    assert_eq!(
        err_inputf_to_int.to_string(),
        "Type Error at 1:12: Type mismatch for variable 'age': expected 'int', got 'str'."
    );
}

#[test]
fn test_int_literal_overflow_returns_parse_error() {
    let err = run_source_captured("big: int = 99999999999999999999999")
        .expect_err("overflowing i64 literal must fail");
    assert!(err.to_string().contains("Invalid integer literal"));
}

#[test]
fn test_typef_for_literals_variables_and_nested_calls() {
    let source = "\
name: str = \"Mofo\"
age: int = -42
t: type = typef(age)
printf(typef(\"hello\"))
printf(typef(100))
printf(typef(name))
printf(t)
printf(typef(t))
printf(typef(typef(100)))";

    let output = run_source_captured(source).expect("typef program should execute");
    assert_eq!(
        output,
        vec![
            "<class 'str'>",
            "<class 'int'>",
            "<class 'str'>",
            "<class 'int'>",
            "<class 'type'>",
            "<class 'type'>",
        ]
    );
}

#[test]
fn test_typef_with_inputf_and_standalone() {
    let source = "\
typef(42)
printf(typef(inputf(\"Enter: \")))";

    let output = run_source_with_input(source, vec!["hello\n".to_string()])
        .expect("typef(inputf(...)) should succeed");

    assert_eq!(output.lines(), vec!["<class 'str'>"]);
    assert_eq!(output.raw(), "Enter: <class 'str'>\n");
}

#[test]
fn test_typef_errors() {
    let missing_arg = run_source_captured("printf(typef())")
        .expect_err("typef() without argument must fail to parse");
    assert!(missing_arg.to_string().contains("Parsing Error at 1:8:"));

    let type_mismatch = run_source_captured("s: str = typef(42)")
        .expect_err("assigning typef(42) to str must fail");
    assert_eq!(
        type_mismatch.to_string(),
        "Type Error at 1:10: Type mismatch for variable 's': expected 'str', got 'type'."
    );

    let undef = run_source_captured("printf(typef(missing))")
        .expect_err("typef(missing) must fail");
    assert_eq!(undef.to_string(), "Type Error at 1:14: Undefined variable 'missing'.");
}

#[test]
fn test_int_arithmetic_operators_and_precedence() {
    let source = "\
a: int = 2 + 3 * 4
b: int = (2 + 3) * 4
c: int = -2 ** 2
d: int = (-2) ** 2
e: int = 2 ** 3 ** 2
f: int = +(-5) + --3
printf(a)
printf(b)
printf(c)
printf(d)
printf(e)
printf(f)
printf(10 - 3 - 2)
printf(2 ** 3 * 2)";

    let output = run_source_captured(source).expect("arithmetic should succeed");
    assert_eq!(output, vec!["14", "20", "-4", "4", "512", "-2", "5", "16"]);
}

#[test]
fn test_python_floor_division_and_modulo_semantics() {
    let source = "\
printf(7 / 2)
printf(7 // 2)
printf(-7 // 2)
printf(-7 % 2)
printf(7 // -2)
printf(7 % -2)
printf(-7 // -2)
printf(-7 % -2)";

    let output = run_source_captured(source).expect("floor div/mod should succeed");
    assert_eq!(output, vec!["3.5", "3", "-4", "1", "-4", "-1", "3", "-1"]);
}

#[test]
fn test_int_builtin_functions() {
    let source = "\
age: int = intf(inputf(\"Age: \"))
next_age: int = age + 1
label: str = \"Next: \" + strf(next_age)
printf(label)
printf(intf())
printf(intf(\"  -42  \"))
printf(strf())
printf(absf(-99))
printf(powf(2, 10))
printf(powf(-2, 3, 5))
printf(minf(9, -3, 4, 0))
printf(maxf(9, -3, 4, 0))";

    let output = run_source_with_input(source, vec!["24\n".to_string()])
        .expect("int builtins should succeed");

    assert_eq!(
        output.lines(),
        vec!["Next: 25", "0", "-42", "", "99", "1024", "2", "-3", "9"]
    );
    assert!(output.raw().starts_with("Age: Next: 25\n"));
}

#[test]
fn test_int_operations_errors_and_edge_cases() {
    let div_zero = run_source_captured("x: float = 10 / 0").expect_err("div by zero must fail");
    assert!(div_zero.to_string().contains("ZeroDivisionError"));

    let mod_zero = run_source_captured("x: int = 10 % 0").expect_err("mod by zero must fail");
    assert!(mod_zero.to_string().contains("ZeroDivisionError"));

    let bad_op = run_source_captured("x: int = 1 + \"a\"").expect_err("int + str must fail");
    assert!(bad_op.to_string().contains("Unsupported operand type(s)"));

    let bad_unary = run_source_captured("x: int = -\"a\"").expect_err("unary - on str must fail");
    assert!(bad_unary.to_string().contains("Bad operand type for unary '-'"));

    let bad_intf = run_source_captured("x: int = intf(\"abc\")").expect_err("intf(\"abc\") must fail");
    assert!(bad_intf.to_string().contains("ValueError"));

    let bad_absf = run_source_captured("x: int = absf(\"abc\")").expect_err("absf(\"abc\") must fail");
    assert!(bad_absf.to_string().contains("Invalid argument type for absf()"));

    let bad_arity = run_source_captured("x: int = powf(2)").expect_err("powf(2) must fail");
    assert!(bad_arity.to_string().contains("powf() expected 2 or 3 argument(s), got 1."));

    let unknown_fn = run_source_captured("x: int = foo(1)").expect_err("unknown fn must fail");
    assert!(unknown_fn.to_string().contains("Unknown function 'foo'"));

    let min_i64 = run_source_captured("m: int = -9223372036854775808\nprintf(m % -1)")
        .expect("i64::MIN % -1 should return 0 without panic");
    assert_eq!(min_i64, vec!["0"]);

    let abs_overflow = run_source_captured("m: int = -9223372036854775808\nprintf(absf(m))")
        .expect_err("absf(i64::MIN) must overflow cleanly");
    assert!(abs_overflow.to_string().contains("OverflowError"));
}

#[test]
fn test_comments_are_skipped_outside_strings() {
    let source = "\
# Full-line comment at top
msg: str = \"hello # not a comment\" # inline comment
# Another comment
x: int = 10 + 5 # inline math comment
printf(msg)
printf(x) # trailing comment without newline";

    let output = run_source_captured(source).expect("comments should be ignored");
    assert_eq!(output, vec!["hello # not a comment", "15"]);
}

#[test]
fn test_line_and_column_error_reporting() {
    let lex_err = run_source_captured("x: int = 1\ny: int = @")
        .expect_err("unexpected character must report line:column");
    assert_eq!(
        lex_err.to_string(),
        "Lexing Error at 2:10: Unexpected character '@'."
    );

    let unterminated = run_source_captured("a: str = \"ok\"\nb: str = \"oops")
        .expect_err("unterminated string must report line:column");
    assert_eq!(
        unterminated.to_string(),
        "Lexing Error at 2:10: Unterminated string literal."
    );

    let parse_err = run_source_captured("a: int = 1\nb \"oops\"")
        .expect_err("parse error must report line:column");
    assert_eq!(
        parse_err.to_string(),
        "Parsing Error at 2:3: Expected ':' or assignment operator after variable name 'b'."
    );
}

#[test]
fn test_bool_type_comparisons_and_logical_operators() {
    let source = "\
a: bool = True
b: bool = False
c: bool = 1 < 5 <= 5 < 10
d: bool = 1 < 5 < 3
e: bool = not b and (10 > 3 or 2 == 5)
printf(a)
printf(b)
printf(typef(a))
printf(c)
printf(d)
printf(e)
printf(\"abc\" < \"abd\")
printf(1 == \"1\")
printf(1 != \"1\")
printf(boolf())
printf(boolf(0))
printf(boolf(-1))
printf(boolf(\"\"))
printf(boolf(\"ok\"))";

    let output = run_source_captured(source).expect("bool program should succeed");
    assert_eq!(
        output,
        vec![
            "True",
            "False",
            "<class 'bool'>",
            "True",
            "False",
            "True",
            "True",
            "False",
            "True",
            "False",
            "False",
            "True",
            "False",
            "True",
        ]
    );
}

#[test]
fn test_logical_and_chained_comparison_short_circuiting() {
    let source = "\
x: bool = False and (1 / 0 == 0)
y: bool = True or (1 / 0 == 0)
z: bool = (1 > 2) and (1 / 0 == 0)
chained: bool = 5 < 3 < (1 / 0)
printf(x)
printf(y)
printf(z)
printf(chained)
printf(0 and 99)
printf(7 and 99)
printf(\"\" or \"fallback\")
printf(\"ok\" or \"fallback\")";

    let output = run_source_captured(source).expect("short-circuiting must avoid div by zero");
    assert_eq!(
        output,
        vec!["False", "True", "False", "False", "0", "99", "fallback", "ok"]
    );
}

#[test]
fn test_bool_and_comparison_errors() {
    let mismatch = run_source_captured("flag: bool = 1")
        .expect_err("assigning int to bool must fail");
    assert_eq!(
        mismatch.to_string(),
        "Type Error at 1:14: Type mismatch for variable 'flag': expected 'bool', got 'int'."
    );

    let bad_cmp = run_source_captured("flag: bool = 1 < \"2\"")
        .expect_err("ordering int and str must fail");
    assert!(bad_cmp.to_string().contains("Unsupported operand type(s) for '<'"));

    let bad_bang = run_source_captured("flag: bool = !True")
        .expect_err("lone '!' must fail lexing");
    assert_eq!(
        bad_bang.to_string(),
        "Lexing Error at 1:14: Unexpected character '!'."
    );
}

#[test]
fn test_variable_reassignment_and_compound_operators() {
    let source = "\
x: int = 10
x = x + 5
x += 3
x -= 2
x *= 2
x //= 5
x //= 2
x **= 3
x %= 5
f: float = 10.0
f /= 4
msg: str = \"Mofo\"
msg += \" Lang\"
flag: bool = True
flag = False
printf(x)
printf(f)
printf(msg)
printf(flag)";

    let output = run_source_captured(source).expect("reassignment should succeed");
    assert_eq!(output, vec!["2", "2.5", "Mofo Lang", "False"]);
}

#[test]
fn test_reassignment_requires_declared_variable_and_matching_type() {
    let undeclared = run_source_captured("_my_var = \"Hello\"")
        .expect_err("assigning to undeclared variable must fail");
    assert_eq!(
        undeclared.to_string(),
        "Type Error at 1:1: Undefined variable '_my_var'."
    );

    let undeclared_compound = run_source_captured("count += 1")
        .expect_err("compound assignment on undeclared variable must fail");
    assert_eq!(
        undeclared_compound.to_string(),
        "Type Error at 1:1: Undefined variable 'count'."
    );

    let type_mismatch = run_source_captured("x: int = 10\nx = \"oops\"")
        .expect_err("reassigning wrong type must fail");
    assert_eq!(
        type_mismatch.to_string(),
        "Type Error at 2:5: Type mismatch for variable 'x': expected 'int', got 'str'."
    );

    let compound_mismatch = run_source_captured("x: int = 10\nx += \"oops\"")
        .expect_err("compound assignment with wrong type must fail");
    assert!(compound_mismatch
        .to_string()
        .contains("Unsupported operand type(s) for '+'"));
}

#[test]
fn test_if_elif_else_and_pass() {
    let source = "\
x: int = 15
if x < 10:
    printf(\"small\")
elif x < 20:
    if x == 15:
        printf(\"exact\")
    else:
        pass
else:
    printf(\"large\")

if False:
    printf(\"never\")
elif False:
    printf(\"never2\")
else:
    printf(\"fallback\")";

    let output = run_source_captured(source).expect("if/elif/else should execute");
    assert_eq!(output, vec!["exact", "fallback"]);
}

#[test]
fn test_while_loop_with_continue_and_break() {
    let source = "\
i: int = 0
sum: int = 0
while i < 10:
    i += 1
    if i % 2 == 0:
        continue
    if i > 7:
        break
    sum += i
printf(sum)
printf(i)";

    let output = run_source_captured(source).expect("while loop should execute");
    // Odd numbers <= 7: 1 + 3 + 5 + 7 = 16; breaks when i == 9
    assert_eq!(output, vec!["16", "9"]);
}

#[test]
fn test_for_rangef_variants_and_nested_loops() {
    let source = "\
for a in rangef(3):
    printf(a)
for b in rangef(2, 5):
    printf(b)
for c in rangef(10, 0, -4):
    printf(c)
for empty in rangef(5, 2):
    printf(empty)
total: int = (
    1 +
    2 +
    3
)
printf(total)";

    let output = run_source_captured(source).expect("for rangef should execute");
    assert_eq!(
        output,
        vec!["0", "1", "2", "2", "3", "4", "10", "6", "2", "6"]
    );
}

#[test]
fn test_control_flow_and_indentation_errors() {
    let bad_dedent = run_source_captured("if True:\n    x: int = 1\n  y: int = 2")
        .expect_err("mismatched dedent must fail");
    assert!(bad_dedent.to_string().contains("Indentation Error at 3:3:"));

    let tab_indent = run_source_captured("if True:\n\tprintf(1)")
        .expect_err("tab indentation must fail");
    assert!(tab_indent.to_string().contains("Indentation Error at 2:1:"));

    let empty_block = run_source_captured("if True:\nprintf(1)")
        .expect_err("missing indent must fail");
    assert!(empty_block.to_string().contains("Expected an indented block"));

    let break_outside = run_source_captured("break")
        .expect_err("break outside loop must fail");
    assert!(break_outside.to_string().contains("'break' outside loop"));

    let continue_outside = run_source_captured("if True:\n    continue")
        .expect_err("continue outside loop must fail");
    assert!(continue_outside.to_string().contains("'continue' outside loop"));

    let zero_step = run_source_captured("for i in rangef(0, 5, 0):\n    printf(i)")
        .expect_err("zero step in rangef must fail");
    assert!(zero_step.to_string().contains("rangef() arg 3 must not be zero"));

    let same_line = run_source_captured("x: int = 1 y: int = 2")
        .expect_err("two statements on one line must fail");
    assert!(same_line.to_string().contains("Expected newline after statement"));
}

#[test]
fn test_float_type_true_division_and_builtins() {
    let source = "\
pi: float = 3.14
half: float = .5
sci: float = 1.5e-2
div_exact: float = 4 / 2
div_frac: float = 5 / 2
neg_pow: float = 2 ** -1
mixed: float = 2 + 0.5 * 3
printf(pi)
printf(half)
printf(sci)
printf(div_exact)
printf(div_frac)
printf(neg_pow)
printf(mixed)
printf(typef(div_exact))
printf(floatf())
printf(floatf(7))
printf(floatf(\"  -3.5  \"))
printf(intf(3.9))
printf(intf(-3.9))
printf(absf(-2.25))
printf(powf(9.0, 0.5))
printf(minf(3, 1.5, 4))
printf(maxf(3, 5.5, 4))
printf(2 == 2.0)
printf(2 < 2.5)
printf(boolf(0.0))
printf(boolf(0.1))";

    let output = run_source_captured(source).expect("float program should succeed");
    assert_eq!(
        output,
        vec![
            "3.14",
            "0.5",
            "0.015",
            "2.0",
            "2.5",
            "0.5",
            "3.5",
            "<class 'float'>",
            "0.0",
            "7.0",
            "-3.5",
            "3",
            "-3",
            "2.25",
            "3.0",
            "1.5",
            "5.5",
            "True",
            "True",
            "False",
            "True",
        ]
    );
}

#[test]
fn test_float_floor_div_mod_and_errors() {
    let source = "\
printf(7.5 // 2)
printf(-7.0 // 2.0)
printf(-7.5 % 2.0)";
    let output = run_source_captured(source).expect("float floor div/mod should succeed");
    assert_eq!(output, vec!["3.0", "-4.0", "0.5"]);

    let div_zero = run_source_captured("x: float = 1.0 / 0.0")
        .expect_err("float division by zero must fail");
    assert!(div_zero.to_string().contains("ZeroDivisionError"));

    let mismatch = run_source_captured("x: int = 5 / 2")
        .expect_err("assigning true division float to int must fail");
    assert_eq!(
        mismatch.to_string(),
        "Type Error at 1:10: Type mismatch for variable 'x': expected 'int', got 'float'."
    );

    let bad_float = run_source_captured("x: float = floatf(\"abc\")")
        .expect_err("invalid floatf string must fail");
    assert!(bad_float.to_string().contains("ValueError"));

    let bad_pow = run_source_captured("x: float = (-2.0) ** 0.5")
        .expect_err("negative float base with fractional exponent must fail");
    assert!(bad_pow.to_string().contains("ValueError"));

    let bad_dot = run_source_captured("x: float = 1.2.3")
        .expect_err("malformed float literal must fail");
    assert!(bad_dot.to_string().contains("Lexing Error at 1:15:"));
}

#[test]
fn test_user_defined_functions_recursion_and_scoping() {
    let source = "\
x: int = 100

def add(a: int, b: int) -> int:
    res: int = a + b
    return res

def greet(name: str):
    printf(\"Hi, \" + name)
    return

def shadow_test(val: int) -> int:
    x: int = val * 2
    return x

def find_first_even(limit: int) -> int:
    for i in rangef(1, limit):
        if i % 2 == 0:
            return i
    return -1

def fib(n: int) -> int:
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

greet(\"Mofo\")
printf(add(7, 8))
printf(shadow_test(5))
printf(x)
printf(find_first_even(5))
printf(find_first_even(2))
printf(fib(7))";

    let output = run_source_captured(source).expect("functions should execute");
    assert_eq!(output, vec!["Hi, Mofo", "15", "10", "100", "2", "-1", "13"]);
}

#[test]
fn test_user_function_global_mutation_and_isolation() {
    let source = "\
counter: int = 0

def inc(step: int):
    counter += step

def outer() -> int:
    secret: int = 42
    return inner()

def inner() -> int:
    return secret

inc(3)
inc(4)
printf(counter)
printf(outer())";

    // Verify global mutation works before calling outer()->inner() lexical isolation test
    let ok_source = "\
counter: int = 0
def inc(step: int):
    counter += step
inc(3)
inc(4)
printf(counter)";
    let ok_out = run_source_captured(ok_source).expect("global mutation should succeed");
    assert_eq!(ok_out, vec!["7"]);

    // Verify inner() cannot access outer()'s local `secret` (lexical, not dynamic scope)
    let iso_err = run_source_captured(source)
        .expect_err("inner() must not see outer() local variables");
    assert_eq!(
        iso_err.to_string(),
        "Type Error at 11:12: Undefined variable 'secret'."
    );
}

#[test]
fn test_user_function_error_cases() {
    let arity = run_source_captured("def f(a: int, b: int) -> int:\n    return a + b\nprintf(f(1))")
        .expect_err("wrong arity must fail");
    assert!(arity.to_string().contains("f() expected 2 argument(s), got 1."));

    let param_type = run_source_captured("def f(a: int) -> int:\n    return a\nprintf(f(\"x\"))")
        .expect_err("wrong param type must fail");
    assert!(param_type
        .to_string()
        .contains("Type mismatch for variable 'a': expected 'int', got 'str'."));

    let ret_type = run_source_captured("def f() -> int:\n    return \"bad\"\nprintf(f())")
        .expect_err("wrong return type must fail");
    assert!(ret_type
        .to_string()
        .contains("Return type mismatch in f(): expected 'int', got 'str'."));

    let missing_ret = run_source_captured("def f() -> int:\n    pass\nprintf(f())")
        .expect_err("missing return on typed function must fail");
    assert!(missing_ret
        .to_string()
        .contains("f() may exit without returning a value of type 'int'."));

    let void_val = run_source_captured("def p():\n    return 1\np()")
        .expect_err("returning value from void function must fail");
    assert!(void_val
        .to_string()
        .contains("p() does not declare a return type and cannot return a value."));

    let void_expr = run_source_captured("def p():\n    pass\nx: int = p()")
        .expect_err("using void function as expression must fail");
    assert!(void_expr
        .to_string()
        .contains("Function 'p()' does not return a value."));

    let ret_outside = run_source_captured("return 1")
        .expect_err("return outside function must fail");
    assert!(ret_outside.to_string().contains("'return' outside function"));

    let rec_limit = run_source_captured("def inf():\n    inf()\ninf()")
        .expect_err("infinite recursion must fail cleanly");
    assert!(rec_limit.to_string().contains("RecursionError"));
}

#[test]
fn test_repl_session_state_expressions_blocks_and_recovery() {
    let input = "\
x: int = 10
x + 5
x += 2
x
1 / 0
def double(n: int) -> int:
    return n * 2

double(x)
def greet(name: str):
    printf(\"Hi \" + name)

greet(\"Mofo\")
exit
";
    let reader = Cursor::new(input.as_bytes());
    let mut prompt_out = Vec::new();
    let mut err_out = Vec::new();
    let (mut execution_service, buffer) = build_buffered_execution_service();

    run_repl_session(reader, &mut prompt_out, &mut err_out, &mut execution_service)
        .expect("REPL session should exit cleanly");

    assert_eq!(buffer.lines(), vec!["15", "12", "24", "Hi Mofo"]);
    let prompts = String::from_utf8(prompt_out).unwrap();
    assert!(prompts.contains("Mofo Language 0.6.0 (REPL)"));
    assert!(prompts.contains(">>> "));
    assert!(prompts.contains("... "));

    let errs = String::from_utf8(err_out).unwrap();
    assert!(errs.contains("ZeroDivisionError"));
}

#[test]
fn test_cli_binary_repl_no_args() {
    let bin = env!("CARGO_BIN_EXE_mofo");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn mofo REPL");

    {
        let stdin = child.stdin.as_mut().expect("failed to open stdin");
        stdin
            .write_all(b"a: int = 21\na * 2\nquit\n")
            .expect("failed to write REPL stdin");
    }

    let output = child.wait_with_output().expect("failed waiting on REPL");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Mofo Language 0.6.0 (REPL)"));
    assert!(stdout.contains("42\n"));
}

#[test]
fn test_static_type_checker_catches_dead_branch_and_uncalled_fn_errors() {
    let dead_branch = run_source_captured("if False:\n    x: int = \"bad\"")
        .expect_err("dead branch type mismatch must be caught statically");
    assert_eq!(
        dead_branch.to_string(),
        "Type Error at 2:14: Type mismatch for variable 'x': expected 'int', got 'str'."
    );

    let uncalled_fn = run_source_captured("def broken(a: int) -> int:\n    return a + \"bad\"")
        .expect_err("uncalled function body must be typechecked");
    assert_eq!(
        uncalled_fn.to_string(),
        "Type Error at 2:12: Unsupported operand type(s) for '+': 'int' and 'str'."
    );

    let branch_leak = run_source_captured("if True:\n    inner: int = 1\nprintf(inner)")
        .expect_err("branch-local declaration must not leak after if");
    assert_eq!(
        branch_leak.to_string(),
        "Type Error at 3:8: Undefined variable 'inner'."
    );

    let partial_return = run_source_captured("def f(b: bool) -> int:\n    if b:\n        return 1")
        .expect_err("missing else return must be caught statically");
    assert!(partial_return
        .to_string()
        .contains("f() may exit without returning a value of type 'int'."));

    let exhaustive_return = run_source_captured(
        "def f(b: bool) -> int:\n    if b:\n        return 1\n    else:\n        return 2\nprintf(f(False))",
    )
    .expect("exhaustive if/else return must pass typecheck");
    assert_eq!(exhaustive_return, vec!["2"]);
}

#[test]
fn test_cli_check_command() {
    let bin = env!("CARGO_BIN_EXE_mofo");
    let dir = TempTestDir::new("cli_check_ok");
    let ok_file = dir.write(
        "functions_test.mofo",
        "def add(a: int, b: int) -> int:\n    return a + b\nprintf(add(2, 3))\n",
    );

    let ok = Command::new(bin)
        .args(["check", ok_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(ok.status.success());
    assert_eq!(String::from_utf8_lossy(&ok.stdout).trim(), "Check passed.");

    let bad_ext = Command::new(bin)
        .args(["check", "README.md"])
        .output()
        .unwrap();
    assert!(!bad_ext.status.success());
    assert!(String::from_utf8_lossy(&bad_ext.stderr).contains(".mofo extension"));

    let tmp_path = std::env::temp_dir().join("mofo_check_fail_test.mofo");
    std::fs::write(&tmp_path, "if False:\n    x: int = \"bad\"\n").unwrap();
    let bad_type = Command::new(bin)
        .args(["check", tmp_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&tmp_path);

    assert!(!bad_type.status.success());
    assert!(String::from_utf8_lossy(&bad_type.stderr)
        .contains("Type Error at 2:14: Type mismatch for variable 'x'"));
}

#[test]
fn test_contracts_requires_ensures_and_assertf_success() {
    let source = "\
counter: int = 0

def safe_div(a: int, b: int) -> int:
    requires b != 0
    ensures result * b + (a % b) == a
    return a // b

def clamp(x: int, low: int, high: int) -> int:
    requires low <= high
    ensures low <= result <= high
    if x < low:
        return low
    elif x > high:
        return high
    return x

def bump(step: int):
    requires step > 0
    ensures counter > 0
    counter += step

q: int = safe_div(17, 5)
c: int = clamp(42, 0, 10)
bump(3)
assertf(q == 3)
assertf(c == 10, \"clamp should cap at 10\")
assertf(counter == 3)
printf(q)
printf(c)
printf(counter)";

    let output = run_source_captured(source).expect("valid contracts should pass");
    assert_eq!(output, vec!["3", "10", "3"]);
}

#[test]
fn test_contract_and_assertion_runtime_failures() {
    let pre_err = run_source_captured(
        "def safe_div(a: int, b: int) -> int:\n    requires b != 0\n    return a // b\nprintf(safe_div(10, 0))",
    )
    .expect_err("violated requires must fail");
    assert_eq!(
        pre_err.to_string(),
        "Execution Error: PreconditionError: safe_div() violated 'requires' contract #1."
    );

    let post_err = run_source_captured(
        "def broken(x: int) -> int:\n    ensures result > x\n    return x\nprintf(broken(5))",
    )
    .expect_err("violated ensures must fail");
    assert_eq!(
        post_err.to_string(),
        "Execution Error: PostconditionError: broken() violated 'ensures' contract #1."
    );

    let assert_default = run_source_captured("assertf(1 == 2)")
        .expect_err("failed assertf must error");
    assert_eq!(
        assert_default.to_string(),
        "Execution Error: AssertionError: assertion failed"
    );

    let assert_custom = run_source_captured("assertf(False, \"bad state\")")
        .expect_err("failed assertf with message must error");
    assert_eq!(
        assert_custom.to_string(),
        "Execution Error: AssertionError: bad state"
    );
}

#[test]
fn test_contract_static_type_and_parse_errors() {
    let non_bool_req = run_source_captured("def f(x: int) -> int:\n    requires x\n    return x")
        .expect_err("non-bool requires must fail typecheck");
    assert!(non_bool_req
        .to_string()
        .contains("requires condition must be 'bool', got 'int'."));

    let non_bool_ens = run_source_captured("def f(x: int) -> int:\n    ensures result + 1\n    return x")
        .expect_err("non-bool ensures must fail typecheck");
    assert!(non_bool_ens
        .to_string()
        .contains("ensures condition must be 'bool', got 'int'."));

    let void_result = run_source_captured("def p():\n    ensures result == 1\n    pass")
        .expect_err("result in void function ensures must fail");
    assert!(void_result
        .to_string()
        .contains("Undefined variable 'result'."));

    let result_in_body = run_source_captured("def f() -> int:\n    ensures result == 1\n    return result")
        .expect_err("result must not leak from ensures into body");
    assert!(result_in_body
        .to_string()
        .contains("Undefined variable 'result'."));

    let non_bool_assert = run_source_captured("assertf(123)")
        .expect_err("non-bool assertf condition must fail");
    assert!(non_bool_assert
        .to_string()
        .contains("assertf() condition must be 'bool', got 'int'."));

    let top_level_req = run_source_captured("requires True")
        .expect_err("top-level requires must fail to parse");
    assert!(top_level_req
        .to_string()
        .contains("'requires'/'ensures' contracts are only allowed at the top of a function body."));

    let contracts_only = run_source_captured("def f() -> int:\n    requires True")
        .expect_err("contract-only body must fail to parse");
    assert!(contracts_only
        .to_string()
        .contains("Function body cannot be empty"));
}

#[test]
fn test_typed_lists_indexing_iteration_and_builtins() {
    let source = "\
empty: list[int] = []
printf(boolf(empty))
nums: list[int] = [10, 20, 30]
words: list[str] = [\"a\", \"b\"]
nested: list[list[int]] = [[1, 2], [3, 4]]

appendf(empty, 7)
appendf(nums, 40)
nums[0] = 5
nums[1] += 5
combined: list[int] = nums + [50]

printf(empty)
printf(typef(empty))
printf(nums)
printf(nums[-1])
printf(words)
printf(nested[1][0])
printf(combined)
printf(lenf(nums))
printf(lenf(\"hello\"))
printf(\"hello\"[-1])
printf(boolf(nums))
printf([1, 2] == [1, 2])

total: int = 0
for x in nums:
    total += x
printf(total)

for ch in \"hi\":
    printf(ch)";

    let output = run_source_captured(source).expect("list operations should succeed");
    assert_eq!(
        output,
        vec![
            "False",
            "[7]",
            "<class 'list[int]'>",
            "[5, 25, 30, 40]",
            "40",
            "['a', 'b']",
            "3",
            "[5, 25, 30, 40, 50]",
            "4",
            "5",
            "o",
            "True",
            "True",
            "100",
            "h",
            "i",
        ]
    );
}

#[test]
fn test_list_shared_reference_mutation_and_contracts() {
    let source = "\
def push_doubled(items: list[int], val: int):
    requires val > 0
    ensures lenf(items) > 0
    appendf(items, val * 2)

def safe_get(items: list[int], idx: int) -> int:
    requires idx >= 0 and idx < lenf(items)
    return items[idx]

xs: list[int] = []
push_doubled(xs, 6)
push_doubled(xs, 9)
printf(safe_get(xs, 1))
printf(xs)";

    let output = run_source_captured(source).expect("list contracts and ref mutation should pass");
    assert_eq!(output, vec!["18", "[12, 18]"]);
}

#[test]
fn test_list_static_and_runtime_errors() {
    let heterogeneous = run_source_captured("xs: list[int] = [1, \"two\"]")
        .expect_err("heterogeneous list must fail typecheck");
    assert!(heterogeneous
        .to_string()
        .contains("List element type mismatch: expected 'int', got 'str'."));

    let empty_untyped = run_source_captured("printf([])")
        .expect_err("unannotated empty list must fail typecheck");
    assert!(empty_untyped
        .to_string()
        .contains("Cannot infer element type of empty list literal '[]'"));

    let bad_append = run_source_captured("xs: list[int] = [1]\nappendf(xs, \"two\")")
        .expect_err("mismatched appendf must fail typecheck");
    assert!(bad_append
        .to_string()
        .contains("Invalid argument type for appendf(): expected 'int', got 'str'."));

    let bad_idx_type = run_source_captured("xs: list[int] = [1]\nprintf(xs[\"0\"])")
        .expect_err("non-int index must fail typecheck");
    assert!(bad_idx_type
        .to_string()
        .contains("Index must be 'int', got 'str'."));

    let str_assign = run_source_captured("s: str = \"abc\"\ns[0] = \"z\"")
        .expect_err("str item assignment must fail typecheck");
    assert!(str_assign
        .to_string()
        .contains("'str' object does not support item assignment."));

    let oob = run_source_captured("xs: list[int] = [1, 2]\nprintf(xs[5])")
        .expect_err("out of bounds index must fail at runtime");
    assert_eq!(oob.to_string(), "Execution Error: IndexError: list index out of range");

    let oob_str = run_source_captured("printf(\"ab\"[-5])")
        .expect_err("out of bounds string index must fail at runtime");
    assert_eq!(
        oob_str.to_string(),
        "Execution Error: IndexError: string index out of range"
    );
}

struct TempTestDir {
    path: std::path::PathBuf,
}

impl TempTestDir {
    fn new(name: &str) -> Self {
        let unique = format!(
            "mofo_test_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn write(&self, rel_path: &str, content: &str) -> std::path::PathBuf {
        let full = self.path.join(rel_path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&full, content).expect("write temp mofo file");
        full
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn test_json_escape_handles_special_chars() {
    assert_eq!(escape_json("a\"b\\c\nd\te"), "a\\\"b\\\\c\\nd\\te");
}

#[test]
fn test_cli_test_runner_passes_with_isolation_and_discovery() {
    let dir = TempTestDir::new("pass_suite");
    dir.write(
        "math_suite.mofo",
        "counter: int = 0\n\ndef test_first():\n    counter += 1\n    assertf(counter == 1)\n\ndef test_second():\n    assertf(counter == 0)\n",
    );
    // Non-test helper script (even one reading stdin) must be compiled but never executed.
    dir.write("nested/stdin_script.mofo", "name: str = inputf()\nprintf(name)\n");
    dir.write(
        "nested/list_suite.mofo",
        "def test_lists():\n    xs: list[int] = [1, 2]\n    appendf(xs, 3)\n    assertf(lenf(xs) == 3)\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("test")
        .arg(&dir.path)
        .output()
        .expect("run mofo test");

    assert!(output.status.success(), "mofo test should succeed: {:?}", output);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("PASS "), "stdout missing PASS: {}", stdout);
    assert!(
        stdout.contains("Test summary: 3 passed, 0 failed, 3 total."),
        "unexpected summary: {}",
        stdout
    );

    let json_output = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("--json")
        .arg("test")
        .arg(&dir.path)
        .output()
        .expect("run mofo --json test");

    assert!(json_output.status.success());
    assert!(json_output.stderr.is_empty());
    let json_stdout = String::from_utf8_lossy(&json_output.stdout);
    assert!(json_stdout.contains("\"ok\":true"));
    assert!(json_stdout.contains("\"command\":\"test\""));
    assert!(json_stdout.contains("\"summary\":{\"total\":3,\"passed\":3,\"failed\":0}"));
    assert!(json_stdout.contains("\"name\":\"test_first\",\"passed\":true,\"error\":null"));
}

#[test]
fn test_cli_test_runner_reports_failures_and_signature_errors() {
    let dir = TempTestDir::new("fail_suite");
    let test_file = dir.write(
        "failing.mofo",
        "def double(x: int) -> int:\n    requires x > 0\n    return x * 2\n\ndef test_ok():\n    assertf(double(3) == 6)\n\ndef test_contract_fail():\n    printf(double(0))\n\ndef test_bad_sig(x: int):\n    assertf(x > 0)\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("test")
        .arg("--json")
        .arg(&test_file)
        .output()
        .expect("run failing mofo test");

    assert!(!output.status.success(), "mofo test must exit non-zero on failure");
    assert!(output.stderr.is_empty(), "json mode must not write stderr");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"ok\":false"));
    assert!(stdout.contains("\"summary\":{\"total\":3,\"passed\":1,\"failed\":2}"));
    assert!(stdout.contains("\"error_type\":\"PreconditionError\""));
    assert!(stdout.contains("\"error_type\":\"InvalidTestSignature\""));
}

#[test]
fn test_cli_json_check_and_run_diagnostics() {
    let dir = TempTestDir::new("json_diag");
    let good_file = dir.write("good.mofo", "x: int = 2 + 3\nprintf(x)\n");
    let type_err_file = dir.write("type_err.mofo", "x: int = \"bad\"\n");
    let runtime_err_file = dir.write("runtime_err.mofo", "assertf(1 == 2, \"boom\")\n");

    let check_ok = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("--json")
        .arg("check")
        .arg(&good_file)
        .output()
        .expect("run --json check");
    assert!(check_ok.status.success());
    assert!(String::from_utf8_lossy(&check_ok.stdout).contains("\"ok\":true,\"command\":\"check\""));

    let check_fail = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("check")
        .arg("--json")
        .arg(&type_err_file)
        .output()
        .expect("run check --json fail");
    assert!(!check_fail.status.success());
    assert!(check_fail.stderr.is_empty());
    let check_fail_out = String::from_utf8_lossy(&check_fail.stdout);
    assert!(check_fail_out.contains("\"ok\":false,\"command\":\"check\""));
    assert!(check_fail_out.contains("\"stage\":\"typecheck\""));
    assert!(check_fail_out.contains("\"error_type\":\"TypeError\""));
    assert!(check_fail_out.contains("\"line\":1,\"column\":"));

    let run_ok = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("--json")
        .arg(&good_file)
        .output()
        .expect("run --json file");
    assert!(run_ok.status.success());
    assert!(String::from_utf8_lossy(&run_ok.stdout).contains("\"ok\":true,\"command\":\"run\""));
    assert!(String::from_utf8_lossy(&run_ok.stdout).contains("\"output\":[\"5\"]"));

    let run_fail = Command::new(env!("CARGO_BIN_EXE_mofo"))
        .arg("--json")
        .arg(&runtime_err_file)
        .output()
        .expect("run --json runtime fail");
    assert!(!run_fail.status.success());
    assert!(run_fail.stderr.is_empty());
    let run_fail_out = String::from_utf8_lossy(&run_fail.stdout);
    assert!(run_fail_out.contains("\"ok\":false,\"command\":\"run\""));
    assert!(run_fail_out.contains("\"stage\":\"runtime\""));
    assert!(run_fail_out.contains("\"error_type\":\"AssertionError\""));
}

#[test]
fn test_static_contract_and_constant_bounds_checks() {
    let false_req = run_source_captured("def f(x: int) -> int:\n    requires False\n    return x")
        .expect_err("statically False requires must fail compile check");
    assert!(false_req
        .to_string()
        .contains("requires condition is statically False"));

    let false_req_cmp =
        run_source_captured("def f(x: int) -> int:\n    requires 2 + 2 == 5\n    return x")
            .expect_err("contradictory constant requires must fail compile check");
    assert!(false_req_cmp
        .to_string()
        .contains("requires condition is statically False"));

    let false_ens = run_source_captured("def f() -> int:\n    ensures not True\n    return 1")
        .expect_err("statically False ensures must fail compile check");
    assert!(false_ens
        .to_string()
        .contains("ensures condition is statically False"));

    let zero_step = run_source_captured("for i in rangef(0, 10, 0):\n    printf(i)")
        .expect_err("rangef zero step must fail statically");
    let zero_step_msg = zero_step.to_string();
    assert!(
        zero_step_msg.starts_with("Type Error at ")
            && zero_step_msg.contains("rangef() arg 3 must not be zero."),
        "unexpected error: {}",
        zero_step_msg
    );

    let oob_literal_pos = run_source_captured("printf([10, 20][2])")
        .expect_err("constant out-of-bounds positive list index must fail statically");
    assert!(oob_literal_pos
        .to_string()
        .contains("Constant list index 2 is out of bounds for length 2."));

    let oob_literal_neg = run_source_captured("printf([10, 20][-3])")
        .expect_err("constant out-of-bounds negative list index must fail statically");
    assert!(oob_literal_neg
        .to_string()
        .contains("Constant list index -3 is out of bounds for length 2."));

    let valid_literal_neg =
        run_source_captured("printf([10, 20][-2])").expect("valid constant negative index passes");
    assert_eq!(valid_literal_neg, vec!["10"]);
}

fn collect_markdown_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .expect("read docs dir")
        .map(|e| e.expect("dir entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_markdown_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

fn extract_mofo_blocks(markdown: &str) -> Vec<(usize, String)> {
    let mut blocks = Vec::new();
    let mut in_block = false;
    let mut start_line = 0;
    let mut current = String::new();

    for (idx, line) in markdown.lines().enumerate() {
        let trimmed = line.trim_start();
        if !in_block {
            if trimmed == "```mofo" {
                in_block = true;
                start_line = idx + 1;
                current.clear();
            }
        } else if trimmed == "```" {
            blocks.push((start_line, current.clone()));
            in_block = false;
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    blocks
}

#[test]
fn test_docs_summary_llms_txt_and_mofo_examples_compile() {
    use mofo_language::cli::test_runner::run_tests;
    use mofo_language::compiler::helpers::dtos::CompileSourceRequest;

    assert!(std::path::Path::new("AGENTS.md").is_file());
    assert!(std::path::Path::new("skills/mofo-language/SKILL.md").is_file());
    assert!(std::path::Path::new("book.toml").is_file());
    assert!(!std::path::Path::new("examples").exists());

    // 1. Every link in docs/SUMMARY.md must exist on disk.
    let summary = std::fs::read_to_string("docs/SUMMARY.md").expect("read docs/SUMMARY.md");
    let mut linked_pages = 0usize;
    for line in summary.lines() {
        if let (Some(open), Some(close)) = (line.find("]("), line.rfind(')')) {
            let target = &line[open + 2..close];
            if target.ends_with(".md") {
                let page_path = std::path::Path::new("docs").join(target);
                assert!(
                    page_path.is_file(),
                    "docs/SUMMARY.md links missing page: {}",
                    page_path.display()
                );
                linked_pages += 1;
            }
        }
    }
    assert!(linked_pages >= 17, "expected all docs chapters in SUMMARY.md");

    // 2. Every ```mofo code block in docs/ must pass Lexer + Parser + TypeChecker.
    let compile_service = build_in_memory_compile_service(HashMap::new());
    let mut md_files = Vec::new();
    collect_markdown_files(std::path::Path::new("docs"), &mut md_files);
    let mut checked_blocks = 0usize;
    let test_dir = TempTestDir::new("docs_snippets");

    for md_path in md_files {
        let content = std::fs::read_to_string(&md_path).expect("read markdown file");
        for (start_line, snippet) in extract_mofo_blocks(&content) {
            compile_service
                .compile_source(CompileSourceRequest {
                    source: snippet.clone(),
                })
                .unwrap_or_else(|err| {
                    panic!(
                        "Doc example failed compile check at {}:{}: {}",
                        md_path.display(),
                        start_line,
                        err
                    )
                });
            checked_blocks += 1;

            if snippet.contains("def test_") {
                let rel = format!("doc_{}.mofo", checked_blocks);
                let file_path = test_dir.write(&rel, &snippet);
                assert!(
                    run_tests(file_path.to_str().unwrap(), false)
                        .expect("run doc def test_* suite"),
                    "Doc test block failed at {}:{}",
                    md_path.display(),
                    start_line
                );
            }
        }
    }
    assert!(
        checked_blocks >= 24,
        "expected >= 24 verified ```mofo blocks in docs/, found {}",
        checked_blocks
    );

    // 3. llms.txt MIN_EXAMPLE must compile and pass `mofo test`.
    let llms = std::fs::read_to_string("llms.txt").expect("read llms.txt");
    let min_example = llms
        .split("## MIN_EXAMPLE\n")
        .nth(1)
        .expect("llms.txt must contain ## MIN_EXAMPLE");
    let min_path = test_dir.write("llms_min.mofo", min_example);
    assert!(run_tests(min_path.to_str().unwrap(), false).expect("run llms.txt MIN_EXAMPLE"));
}

#[test]
fn test_slicing_and_membership_operators() {
    let source = "\
nums: list[int] = [10, 20, 30, 40, 50]
printf(nums[1:4])
printf(nums[:2])
printf(nums[3:])
printf(nums[::-1])
printf(nums[-4:-1])
copy: list[int] = nums[:]
appendf(copy, 99)
printf(lenf(nums))
printf(lenf(copy))

word: str = \"MofoLang\"
printf(word[0:4])
printf(word[4:])
printf(word[::-1])

printf(\"fo\" in \"mofo\")
printf(\"xyz\" not in \"mofo\")
printf(30 in nums)
printf(99 not in nums)
floats: list[float] = [1.0, 2.5]
printf(1 in floats)
printf(2 in nums == True)";

    let output = run_source_captured(source).expect("slicing and membership should pass");
    assert_eq!(
        output,
        vec![
            "[20, 30, 40]",
            "[10, 20]",
            "[40, 50]",
            "[50, 40, 30, 20, 10]",
            "[20, 30, 40]",
            "5",
            "6",
            "Mofo",
            "Lang",
            "gnaLofoM",
            "True",
            "True",
            "True",
            "True",
            "True",
            "False",
        ]
    );
}

#[test]
fn test_popf_sortf_splitf_joinf_and_trimf() {
    let source = "\
nums: list[int] = [30, 10, 40, 20]
sortf(nums)
printf(nums)
printf(popf(nums))
printf(popf(nums, 0))
printf(nums)

words: list[str] = splitf(\"  banana   apple  cherry  \")
sortf(words)
printf(joinf(\"-\", words))

csv: list[str] = splitf(trimf(\"  x,y,z  \"), \",\")
printf(csv)
printf(trimf(\" \t hello \n\"))";

    let output = run_source_captured(source).expect("collection & string builtins should pass");
    assert_eq!(
        output,
        vec![
            "[10, 20, 30, 40]",
            "40",
            "10",
            "[20, 30]",
            "apple-banana-cherry",
            "['x', 'y', 'z']",
            "hello",
        ]
    );
}

#[test]
fn test_milestone14_static_and_runtime_errors() {
    let zero_slice_static = run_source_captured("xs: list[int] = [1, 2]\nprintf(xs[::0])")
        .expect_err("static slice step 0 must fail check");
    assert!(zero_slice_static
        .to_string()
        .contains("Slice step cannot be zero."));

    let zero_slice_dyn =
        run_source_captured("step: int = 0\nxs: list[int] = [1, 2]\nprintf(xs[::step])")
            .expect_err("dynamic slice step 0 must fail at runtime");
    assert!(zero_slice_dyn
        .to_string()
        .contains("slice step cannot be zero"));

    let bad_slice_idx = run_source_captured("xs: list[int] = [1, 2]\nprintf(xs[\"0\":1])")
        .expect_err("non-int slice bound must fail typecheck");
    assert!(bad_slice_idx
        .to_string()
        .contains("Slice indices must be 'int', got 'str'."));

    let bad_in_str = run_source_captured("printf(1 in \"123\")")
        .expect_err("int in str must fail typecheck");
    assert!(bad_in_str
        .to_string()
        .contains("'in <str>' requires string as left operand, not 'int'."));

    let bad_in_rhs = run_source_captured("printf(1 in 123)")
        .expect_err("non-iterable in rhs must fail typecheck");
    assert!(bad_in_rhs
        .to_string()
        .contains("Argument of type 'int' is not iterable for 'in'."));

    let bad_sort_nested = run_source_captured("m: list[list[int]] = [[1]]\nsortf(m)")
        .expect_err("sorting nested list must fail typecheck");
    assert!(bad_sort_nested
        .to_string()
        .contains("Cannot sort list of element type 'list[int]'."));

    let sort_as_val = run_source_captured("xs: list[int] = [1]\ny: int = sortf(xs)")
        .expect_err("sortf used as value must fail typecheck");
    assert!(sort_as_val
        .to_string()
        .contains("Function 'sortf()' does not return a value."));

    let pop_empty = run_source_captured("xs: list[int] = []\nprintf(popf(xs))")
        .expect_err("popf on empty list must fail at runtime");
    assert_eq!(pop_empty.to_string(), "Execution Error: IndexError: pop from empty list");

    let split_empty_sep = run_source_captured("printf(splitf(\"a,b\", \"\"))")
        .expect_err("splitf with empty sep must fail at runtime");
    assert_eq!(
        split_empty_sep.to_string(),
        "Execution Error: ValueError: empty separator"
    );

    let bad_join = run_source_captured("nums: list[int] = [1, 2]\nprintf(joinf(\",\", nums))")
        .expect_err("joinf on list[int] must fail typecheck");
    assert!(bad_join
        .to_string()
        .contains("Invalid argument type for joinf(): expected 'list[str]', got 'list[int]'."));
}

#[test]
fn test_typed_dicts_operations_iteration_and_contracts() {
    let source = "\
def add_score(board: dict[str, int], player: str, delta: int):
    requires delta >= 0
    ensures player in board
    if player in board:
        board[player] += delta
    else:
        board[player] = delta

scores: dict[str, int] = {\"alice\": 10}
add_score(scores, \"alice\", 5)
add_score(scores, \"bob\", 12)
empty_map: dict[int, bool] = {}
empty_map[1] = True

groups: dict[str, list[int]] = {\"evens\": [2, 4], \"empty\": []}
appendf(groups[\"empty\"], 9)

printf(scores)
printf(lenf(scores))
printf(keysf(scores))
printf(valuesf(scores))
printf(empty_map)
printf(groups[\"empty\"])
printf(\"bob\" in scores)
printf(\"eve\" not in scores)
printf(typef(scores))

for k in scores:
    printf(k + \"=\" + strf(scores[k]))";

    let output = run_source_captured(source).expect("dict operations should succeed");
    assert_eq!(
        output,
        vec![
            "{'alice': 15, 'bob': 12}",
            "2",
            "['alice', 'bob']",
            "[15, 12]",
            "{1: True}",
            "[9]",
            "True",
            "True",
            "<class 'dict[str, int]'>",
            "alice=15",
            "bob=12",
        ]
    );
}

#[test]
fn test_dict_static_and_runtime_errors() {
    let empty_untyped = run_source_captured("printf({})")
        .expect_err("untyped empty dict literal must fail typecheck");
    assert!(empty_untyped
        .to_string()
        .contains("Cannot infer key/value types of empty dict literal '{}'"));

    let bad_key_decl = run_source_captured("d: dict[float, int] = {}")
        .expect_err("float dict key must fail typecheck");
    assert!(bad_key_decl
        .to_string()
        .contains("Unsupported dict key type 'float'"));

    let bad_key_literal = run_source_captured("d: dict[list[int], int] = {[1]: 2}")
        .expect_err("list dict key must fail typecheck");
    assert!(bad_key_literal
        .to_string()
        .contains("Unsupported type")
        || bad_key_literal
            .to_string()
            .contains("Unsupported dict key type"));

    let mismatch_val = run_source_captured("d: dict[str, int] = {\"a\": \"bad\"}")
        .expect_err("mismatched dict value must fail typecheck");
    assert!(mismatch_val
        .to_string()
        .contains("Dict value type mismatch: expected 'int', got 'str'."));

    let mismatch_lookup = run_source_captured("d: dict[str, int] = {\"a\": 1}\nprintf(d[42])")
        .expect_err("wrong dict key lookup must fail typecheck");
    assert!(mismatch_lookup
        .to_string()
        .contains("Dict key must be 'str', got 'int'."));

    let mismatch_assign = run_source_captured("d: dict[str, int] = {\"a\": 1}\nd[\"b\"] = \"x\"")
        .expect_err("wrong dict value assign must fail typecheck");
    assert!(mismatch_assign
        .to_string()
        .contains("Type mismatch in dict assignment: expected 'int', got 'str'."));

    let bad_in_key = run_source_captured("d: dict[str, int] = {\"a\": 1}\nprintf(1 in d)")
        .expect_err("wrong key type for in dict must fail typecheck");
    assert!(bad_in_key
        .to_string()
        .contains("Cannot check 'int' key membership in 'dict[str, int]'."));

    let missing_key = run_source_captured("d: dict[str, int] = {\"a\": 1}\nprintf(d[\"missing\"])")
        .expect_err("missing key lookup must fail at runtime");
    assert_eq!(missing_key.to_string(), "Execution Error: KeyError: missing");

    let missing_compound =
        run_source_captured("d: dict[str, int] = {\"a\": 1}\nd[\"missing\"] += 1")
            .expect_err("compound assign on missing key must fail at runtime");
    assert_eq!(
        missing_compound.to_string(),
        "Execution Error: KeyError: missing"
    );
}

#[test]
fn test_option_type_none_narrowing_getf_and_unwrapf() {
    let source = "\
def safe_score(board: dict[str, int], name: str) -> int:
    found: Option[int] = getf(board, name)
    if found == None:
        return 0
    return found + 1

def require_some(val: Option[int]) -> int:
    requires val != None
    return val * 2

def with_else(val: Option[str]) -> str:
    if val == None:
        return \"empty\"
    else:
        return val + \"!\"

a: Option[int] = None
b: Option[int] = 20
xs: list[Option[int]] = [1, None]
appendf(xs, 3)

scores: dict[str, int] = {\"alice\": 41}
printf(a)
printf(b)
printf(xs)
printf(safe_score(scores, \"alice\"))
printf(safe_score(scores, \"bob\"))
printf(require_some(15))
printf(with_else(None))
printf(with_else(\"hi\"))
printf(unwrapf(getf(scores, \"alice\")))
printf(unwrapf(getf(scores, \"bob\"), -1))
printf(boolf(a))";

    let output = run_source_captured(source).expect("Option[T] narrowing and helpers should pass");
    assert_eq!(
        output,
        vec![
            "None", "20", "[1, None, 3]", "42", "0", "30", "empty", "hi!", "41", "-1", "False",
        ]
    );
}

#[test]
fn test_option_static_and_runtime_errors() {
    let none_to_int = run_source_captured("x: int = None")
        .expect_err("assigning None to non-Option int must fail check");
    assert!(none_to_int
        .to_string()
        .contains("Type mismatch for variable 'x': expected 'int', got 'None'."));

    let opt_to_int = run_source_captured("x: Option[int] = 5\ny: int = x")
        .expect_err("assigning unnarrowed Option[int] to int must fail check");
    assert!(opt_to_int
        .to_string()
        .contains("Type mismatch for variable 'y': expected 'int', got 'Option[int]'."));

    let opt_arith = run_source_captured("x: Option[int] = 5\nprintf(x + 1)")
        .expect_err("arithmetic on unnarrowed Option[int] must fail check");
    assert!(opt_arith
        .to_string()
        .contains("Unsupported operand type(s) for '+': 'Option[int]' and 'int'."));

    let bad_branch_no_return = run_source_captured(
        "def f(x: Option[int]) -> int:\n    if x == None:\n        printf(0)\n    return x",
    )
    .expect_err("non-exiting if == None must not narrow after if");
    assert!(bad_branch_no_return
        .to_string()
        .contains("Return type mismatch in f(): expected 'int', got 'Option[int]'."));

    let nested_opt = run_source_captured("x: Option[Option[int]] = None")
        .expect_err("nested Option must fail check");
    assert!(nested_opt
        .to_string()
        .contains("Nested 'Option[Option[...]]' is not supported."));

    let unwrap_none = run_source_captured("x: Option[int] = None\nprintf(unwrapf(x))")
        .expect_err("unwrapf on None without default must fail at runtime");
    assert_eq!(
        unwrap_none.to_string(),
        "Execution Error: ValueError: called unwrapf() on None"
    );

    let req_opt_violation = run_source_captured(
        "def need(x: Option[int]) -> int:\n    requires x != None\n    return x\nprintf(need(None))",
    )
    .expect_err("violated requires x != None must raise PreconditionError");
    assert_eq!(
        req_opt_violation.to_string(),
        "Execution Error: PreconditionError: need() violated 'requires' contract #1."
    );
}

#[test]
fn test_multi_file_modules_imports_diamond_dedup_and_cli_test() {
    let dir = TempTestDir::new("modules_suite");
    dir.write(
        "shared/base.mofo",
        "printf(\"base_init\")\nOFFSET: int = 100\ndef helper(x: int) -> int:\n    return x + OFFSET\n",
    );
    dir.write(
        "lib/left.mofo",
        "from ..shared.base import helper as base_helper\ndef helper(x: int) -> int:\n    return x * 2\ndef compute_left(x: int) -> int:\n    return base_helper(helper(x))\n",
    );
    dir.write(
        "lib/right.mofo",
        "import ..shared.base as b\nSCALE: int = 3\ndef compute_right(x: int) -> int:\n    return b.helper(x * SCALE)\n",
    );
    let main_file = dir.write(
        "main.mofo",
        "import lib.left as left\nfrom lib.right import compute_right, SCALE\n\ndef helper(x: int) -> int:\n    return x + 1\n\nprintf(left.compute_left(5))\nprintf(compute_right(4))\nprintf(SCALE)\nprintf(helper(9))\n",
    );
    dir.write(
        "calc_test.mofo",
        "from lib.left import compute_left\nfrom shared.base import OFFSET\n\ndef test_imports_work():\n    assertf(compute_left(5) == 110)\n    assertf(OFFSET == 100)\n",
    );

    let bin = env!("CARGO_BIN_EXE_mofo");
    let run_out = Command::new(bin)
        .arg("--json")
        .arg(&main_file)
        .output()
        .expect("run multi-file main.mofo");
    assert!(run_out.status.success(), "run failed: {:?}", run_out);
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    // Diamond import `shared/base.mofo` must initialize only once!
    assert!(
        stdout.contains("\"output\":[\"base_init\",\"110\",\"112\",\"3\",\"10\"]"),
        "unexpected output: {}",
        stdout
    );

    let test_out = Command::new(bin)
        .arg("--json")
        .arg("test")
        .arg(&dir.path)
        .output()
        .expect("run mofo test on multi-file project");
    assert!(test_out.status.success(), "test failed: {:?}", test_out);
    let test_stdout = String::from_utf8_lossy(&test_out.stdout);
    assert!(test_stdout.contains("\"ok\":true"));
    assert!(test_stdout.contains("\"summary\":{\"total\":1,\"passed\":1,\"failed\":0}"));
}

#[test]
fn test_module_import_error_cases() {
    let mut files = HashMap::new();
    files.insert("a.mofo".to_string(), "import b\n".to_string());
    files.insert("b.mofo".to_string(), "import a\n".to_string());
    files.insert(
        "utils.mofo".to_string(),
        "CONST: int = 7\ndef add(a: int, b: int) -> int:\n    return a + b\n".to_string(),
    );
    files.insert(
        "bad_symbol.mofo".to_string(),
        "from utils import missing\n".to_string(),
    );
    files.insert(
        "bad_attr.mofo".to_string(),
        "import utils\nprintf(utils.missing)\n".to_string(),
    );
    files.insert(
        "bad_call.mofo".to_string(),
        "import utils\nprintf(utils.nope(1))\n".to_string(),
    );
    files.insert(
        "uncalled_mod_fn.mofo".to_string(),
        "import utils\nprintf(utils.add)\n".to_string(),
    );
    files.insert(
        "missing_mod.mofo".to_string(),
        "import nowhere\n".to_string(),
    );
    files.insert(
        "nested_import.mofo".to_string(),
        "def f():\n    import utils\n".to_string(),
    );

    let compiler = build_in_memory_compile_service(files);

    let circ = compiler
        .compile_file(CompileFileRequest {
            path: "a.mofo".to_string(),
        })
        .expect_err("circular import must fail");
    assert!(circ.to_string().contains("Circular import detected"));

    let bad_sym = compiler
        .compile_file(CompileFileRequest {
            path: "bad_symbol.mofo".to_string(),
        })
        .expect_err("missing imported name must fail");
    assert!(bad_sym
        .to_string()
        .contains("Cannot import name 'missing' from module 'utils'."));

    let bad_attr = compiler
        .compile_file(CompileFileRequest {
            path: "bad_attr.mofo".to_string(),
        })
        .expect_err("missing module attribute must fail");
    assert!(bad_attr
        .to_string()
        .contains("Module 'utils' has no attribute 'missing'."));

    let bad_call = compiler
        .compile_file(CompileFileRequest {
            path: "bad_call.mofo".to_string(),
        })
        .expect_err("missing module function must fail");
    assert!(bad_call
        .to_string()
        .contains("Module 'utils' has no function 'nope'."));

    let uncalled = compiler
        .compile_file(CompileFileRequest {
            path: "uncalled_mod_fn.mofo".to_string(),
        })
        .expect_err("module function without () must fail");
    assert!(uncalled
        .to_string()
        .contains("Module function 'utils.add' must be called with '()'."));

    let missing_mod = compiler
        .compile_file(CompileFileRequest {
            path: "missing_mod.mofo".to_string(),
        })
        .expect_err("missing module must fail");
    assert!(missing_mod
        .to_string()
        .contains("Cannot import module 'nowhere'"));

    let nested = compiler
        .compile_file(CompileFileRequest {
            path: "nested_import.mofo".to_string(),
        })
        .expect_err("nested import must fail");
    assert!(nested
        .to_string()
        .contains("import statements are only allowed at module top level."));
}

#[test]
fn test_struct_records_nested_fields_invariants_and_imports() {
    let dir = TempTestDir::new("struct_mod");
    dir.write(
        "geo.mofo",
        "struct Point:\n    x: float\n    y: float\n    requires x >= 0.0 and y >= 0.0\n\ndef move_x(p: Point, dx: float):\n    p.x += dx\n",
    );
    let main_file = dir.write(
        "main.mofo",
        "from geo import Point, move_x\n\nstruct Box:\n    origin: Point\n    items: list[Option[int]]\n\np: Point = Point(1.0, 2.0)\nb: Box = Box(p, [1, None])\nb.origin.y += 3.0\nmove_x(p, 4.0)\nappendf(b.items, 7)\nmaybe_box: Option[Box] = b\nprintf(p.x)\nprintf(p.y)\nprintf(b.items)\nprintf(maybe_box != None)\n",
    );

    let bin = env!("CARGO_BIN_EXE_mofo");
    let run_out = Command::new(bin)
        .arg("--json")
        .arg(&main_file)
        .output()
        .expect("run struct module main.mofo");
    assert!(run_out.status.success(), "run failed: {:?}", run_out);
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(
        stdout.contains("\"output\":[\"5.0\",\"5.0\",\"[1, None, 7]\",\"True\"]"),
        "unexpected output: {}",
        stdout
    );
}

#[test]
fn test_struct_static_and_runtime_errors() {
    let bad_field = run_source_captured("struct P:\n    x: int\np: P = P(1)\nprintf(p.y)")
        .expect_err("unknown struct field read must fail typecheck");
    assert!(bad_field
        .to_string()
        .contains("Struct 'P' has no field 'y'."));

    let bad_assign_type =
        run_source_captured("struct P:\n    x: int\np: P = P(1)\np.x = \"bad\"")
            .expect_err("mismatched struct field assignment must fail typecheck");
    assert!(bad_assign_type
        .to_string()
        .contains("Type mismatch for field 'x': expected 'int', got 'str'."));

    let dup_field = run_source_captured("struct P:\n    x: int\n    x: str")
        .expect_err("duplicate struct field must fail typecheck");
    assert!(dup_field
        .to_string()
        .contains("Duplicate field 'x' in struct 'P'."));

    let static_false_inv = run_source_captured("struct P:\n    x: int\n    requires False")
        .expect_err("statically False struct invariant must fail typecheck");
    assert!(static_false_inv
        .to_string()
        .contains("struct invariant is statically False."));

    let unknown_type = run_source_captured("x: Bogus = 1")
        .expect_err("unknown type name must fail typecheck");
    assert!(unknown_type
        .to_string()
        .contains("Unsupported type 'Bogus'."));

    let ctor_inv = run_source_captured(
        "struct Pos:\n    x: int\n    requires x > 0\np: Pos = Pos(0)",
    )
    .expect_err("violated struct ctor invariant must fail at runtime");
    assert_eq!(
        ctor_inv.to_string(),
        "Execution Error: PreconditionError: Pos() violated 'requires' contract #1."
    );

    let mut_inv = run_source_captured(
        "struct Pos:\n    x: int\n    requires x > 0\np: Pos = Pos(5)\np.x = -2",
    )
    .expect_err("violated struct field mutation invariant must fail at runtime");
    assert_eq!(
        mut_inv.to_string(),
        "Execution Error: PreconditionError: Pos() violated 'requires' contract #1."
    );
}

#[test]
fn test_string_escapes_and_formatting_builtins() {
    let source = "\
escaped: str = \"a\\tb\\\\c\\\"d\\ne\"
printf(trimf(\"\\n\\t  hello \\t\\r\"))
printf(escaped)
printf(formatf(\"Hi {}, {{x}}={} ok={}\", \"Mofo\", 42, True))
printf(replacef(\"foo-bar-foo\", \"foo\", \"baz\"))
printf(upperf(\"Abc!\"))
printf(lowerf(\"Abc!\"))";

    let out = run_source_with_input(source, Vec::new())
        .expect("string escapes and formatf builtins should pass");
    assert_eq!(
        out.lines(),
        vec![
            "hello",
            "a\tb\\c\"d\ne",
            "Hi Mofo, {x}=42 ok=True",
            "baz-bar-baz",
            "ABC!",
            "abc!",
        ]
    );

    let invalid_esc = run_source_captured("s: str = \"\\q\"")
        .expect_err("invalid string escape must fail lexing");
    assert!(invalid_esc
        .to_string()
        .contains("Invalid escape sequence '\\q'."));

    let bad_fmt_static = run_source_captured("printf(formatf(\"{} {}\", 1))")
        .expect_err("mismatched formatf literal placeholders must fail typecheck");
    assert!(bad_fmt_static
        .to_string()
        .contains("formatf() template expects 2 argument(s), got 1."));

    let bad_fmt_syntax = run_source_captured("printf(formatf(\"{unclosed\", 1))")
        .expect_err("malformed formatf template must fail typecheck");
    assert!(bad_fmt_syntax
        .to_string()
        .contains("Invalid or unclosed '{'"));

    let bad_fmt_dyn = run_source_captured("t: str = \"{} {}\"\nprintf(formatf(t, 1))")
        .expect_err("dynamic mismatched formatf must fail at runtime");
    assert_eq!(
        bad_fmt_dyn.to_string(),
        "Execution Error: ValueError: formatf() template expects 2 argument(s), got 1."
    );
}

#[test]
fn test_env_args_and_file_io_in_memory_ports() {
    use mofo_language::runtime::adapters::memory::env_provider::InMemoryEnvProvider;
    use mofo_language::runtime::adapters::memory::file_system::InMemoryFileSystem;
    use mofo_language::runtime::adapters::wiring::build_execution_service::build_buffered_execution_service_with_env_fs;

    let mut files = HashMap::new();
    files.insert("seed.txt".to_string(), "initial data".to_string());
    let fs = InMemoryFileSystem::from_files(files);

    let mut vars = HashMap::new();
    vars.insert("MOFO_MODE".to_string(), "sandbox".to_string());
    let env = InMemoryEnvProvider::new(vec!["--flag".to_string(), "val".to_string()], vars);

    let source = "\
args: list[str] = argsf()
printf(joinf(\",\", args))
mode: Option[str] = envf(\"MOFO_MODE\")
missing_env: Option[str] = envf(\"DOES_NOT_EXIST\")
printf(unwrapf(mode, \"none\"))
printf(unwrapf(missing_env, \"fallback\"))
printf(existsf(\"seed.txt\"))
printf(existsf(\"out.txt\"))
writef(\"out.txt\", formatf(\"{}:{}\", readf(\"seed.txt\"), lenf(args)))
printf(existsf(\"out.txt\"))
printf(readf(\"out.txt\"))";

    let mut vfs = HashMap::new();
    vfs.insert("main.mofo".to_string(), source.to_string());
    let compile_service = build_in_memory_compile_service(vfs);
    let compiled = compile_service
        .compile_file(CompileFileRequest {
            path: "main.mofo".to_string(),
        })
        .expect("env/fs test source should compile");

    let instructions = program_to_instructions(compiled.program);
    let (mut exec, buffer, fs_handle) =
        build_buffered_execution_service_with_env_fs(Vec::new(), fs, env);
    let report = exec
        .execute_program(ExecuteProgramRequest { instructions })
        .expect("in-memory port execution should succeed");

    assert_eq!(report.status, ExecutionStatus::Completed);
    assert_eq!(
        buffer.lines(),
        vec![
            "--flag,val",
            "sandbox",
            "fallback",
            "True",
            "False",
            "True",
            "initial data:2",
        ]
    );
    assert_eq!(
        fs_handle.read_stored("out.txt").as_deref(),
        Some("initial data:2")
    );

    let mut err_files = HashMap::new();
    err_files.insert("missing.mofo".to_string(), "printf(readf(\"nope.txt\"))".to_string());
    let compile_err = build_in_memory_compile_service(err_files)
        .compile_file(CompileFileRequest {
            path: "missing.mofo".to_string(),
        })
        .expect("valid syntax");
    let (mut exec_err, _, _) = build_buffered_execution_service_with_env_fs(
        Vec::new(),
        InMemoryFileSystem::new(),
        InMemoryEnvProvider::new(Vec::new(), HashMap::new()),
    );
    let runtime_err = exec_err
        .execute_program(ExecuteProgramRequest {
            instructions: program_to_instructions(compile_err.program),
        })
        .expect_err("reading missing file must yield IoError");
    assert!(matches!(runtime_err.inner(), RuntimeError::IoError(_)));
}

#[test]
fn test_env_args_and_file_io_static_errors() {
    let cases = vec![
        ("argsf(1)", "argsf() expected 0 argument(s), got 1."),
        ("e: Option[str] = envf(1)", "Invalid argument type for envf(): expected 'str', got 'int'."),
        ("b: bool = existsf(1)", "Invalid argument type for existsf(): expected 'str', got 'int'."),
        ("s: str = readf(1)", "Invalid argument type for readf(): expected 'str', got 'int'."),
        ("writef(1, \"x\")", "Invalid argument type for writef(): expected 'str', got 'int'."),
        ("writef(\"a\", 1)", "Invalid argument type for writef(): expected 'str', got 'int'."),
        ("x: str = writef(\"a\", \"b\")", "Function 'writef()' does not return a value."),
    ];
    for (src, expected_msg) in cases {
        let err = run_source_captured(src).expect_err("invalid call must fail static typecheck");
        assert!(
            err.to_string().contains(expected_msg),
            "source `{}` produced `{}` without `{}`",
            src,
            err,
            expected_msg
        );
    }
}

#[test]
fn test_cli_args_env_and_file_io_end_to_end() {
    let dir = TempTestDir::new("cli_io_env_args");
    let data_path = dir.path.join("note.txt");
    let data_str = data_path.to_str().expect("utf8 path").replace('\\', "\\\\");

    let script = format!(
        "\
args: list[str] = argsf()
env_val: str = unwrapf(envf(\"MOFO_TEST_TOKEN\"), \"unset\")
path: str = \"{}\"
writef(path, formatf(\"{{}}|{{}}\", joinf(\":\", args), env_val))
printf(existsf(path))
printf(readf(path))",
        data_str
    );
    let script_path = dir.write("io_demo.mofo", &script);
    let test_script = format!(
        "\
def test_sandbox_isolation():
    assertf(lenf(argsf()) == 0)
    assertf(envf(\"MOFO_TEST_TOKEN\") == None)
    assertf(not existsf(\"{}\"))",
        data_str
    );
    let test_script_path = dir.write("test_isolation.mofo", &test_script);
    let script_arg0 = script_path.to_str().expect("utf8 path").to_string();

    let bin = env!("CARGO_BIN_EXE_mofo");
    let json_run = Command::new(bin)
        .env("MOFO_TEST_TOKEN", "ok_env")
        .arg("--json")
        .arg(&script_path)
        .arg("alpha")
        .arg("beta")
        .output()
        .expect("run mofo --json with script args");
    assert!(
        json_run.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&json_run.stderr)
    );
    let stdout = String::from_utf8_lossy(&json_run.stdout);
    let expected_payload = format!("{}:alpha:beta|ok_env", script_arg0);
    let expected_json = format!("\"output\":[\"True\",\"{}\"]", escape_json(&expected_payload));
    assert!(
        stdout.contains(&expected_json),
        "unexpected json output: {}",
        stdout
    );
    assert_eq!(
        std::fs::read_to_string(&data_path).expect("written file exists"),
        expected_payload
    );

    let test_run = Command::new(bin)
        .env("MOFO_TEST_TOKEN", "ok_env")
        .arg("--json")
        .arg("test")
        .arg(&test_script_path)
        .output()
        .expect("run mofo --json test");
    assert!(
        test_run.status.success(),
        "mofo test isolation failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&test_run.stdout),
        String::from_utf8_lossy(&test_run.stderr)
    );
}

#[test]
fn test_result_type_ok_err_narrowing_and_try_builtins() {
    use mofo_language::runtime::adapters::memory::env_provider::InMemoryEnvProvider;
    use mofo_language::runtime::adapters::memory::file_system::InMemoryFileSystem;
    use mofo_language::runtime::adapters::wiring::build_execution_service::build_buffered_execution_service_with_env_fs;

    let mut files = HashMap::new();
    files.insert("cfg.txt".to_string(), "  84 ".to_string());
    let fs = InMemoryFileSystem::from_files(files);
    let env = InMemoryEnvProvider::new(Vec::new(), HashMap::new());

    let source = "\
def safe_div(a: int, b: int) -> Result[int, str]:
    if b == 0:
        return Err(\"zero\")
    return Ok(a // b)

def extract_checked(r: Result[int, str]) -> int:
    requires is_okf(r)
    return unwrap_okf(r) + 1

def parse_from_file(path: str) -> Result[int, str]:
    text_res: Result[str, str] = try_readf(path)
    if is_errf(text_res):
        return Err(unwrap_errf(text_res))
    raw: str = unwrap_okf(text_res)
    num_res: Result[int, str] = try_intf(raw)
    if not is_okf(num_res):
        return Err(unwrap_errf(num_res))
    return Ok(unwrap_okf(num_res))

r_ok: Result[int, str] = safe_div(20, 4)
r_err: Result[int, str] = safe_div(20, 0)
printf(r_ok)
printf(r_err)
printf(r_ok == Ok(5))
printf(r_err == Err(\"zero\"))
printf(extract_checked(r_ok))
printf(unwrap_okf(r_err, -1))

empty_ok: Result[list[int], str] = Ok([])
printf(lenf(unwrap_okf(empty_ok)))

from_cfg: Result[int, str] = parse_from_file(\"cfg.txt\")
from_missing: Result[int, str] = parse_from_file(\"missing.txt\")
bad_num: Result[int, str] = try_intf(\"abc\")
if is_okf(from_cfg):
    printf(unwrap_okf(from_cfg))
if is_errf(from_missing):
    printf(\"missing_file\")
if is_errf(bad_num):
    printf(unwrap_errf(bad_num))";

    let mut vfs = HashMap::new();
    vfs.insert("main.mofo".to_string(), source.to_string());
    let compiled = build_in_memory_compile_service(vfs)
        .compile_file(CompileFileRequest {
            path: "main.mofo".to_string(),
        })
        .expect("result program should compile");

    let (mut exec, buffer, _) =
        build_buffered_execution_service_with_env_fs(Vec::new(), fs, env);
    let report = exec
        .execute_program(ExecuteProgramRequest {
            instructions: program_to_instructions(compiled.program),
        })
        .expect("result execution should pass");

    assert_eq!(report.status, ExecutionStatus::Completed);
    assert_eq!(
        buffer.lines(),
        vec![
            "Ok(5)",
            "Err('zero')",
            "True",
            "True",
            "6",
            "-1",
            "0",
            "84",
            "missing_file",
            "Invalid int literal 'abc'.",
        ]
    );

    // Multi-file import with Result[Struct, str]
    let mut mod_files = HashMap::new();
    mod_files.insert(
        "item_mod.mofo".to_string(),
        "struct Box:\n    val: int\ndef make_box(n: int) -> Result[Box, str]:\n    if n < 0:\n        return Err(\"neg\")\n    return Ok(Box(n))".to_string(),
    );
    mod_files.insert(
        "entry.mofo".to_string(),
        "from item_mod import Box, make_box\nr: Result[Box, str] = make_box(7)\nif is_okf(r):\n    printf(unwrap_okf(r).val)".to_string(),
    );
    let mod_compiled = build_in_memory_compile_service(mod_files)
        .compile_file(CompileFileRequest {
            path: "entry.mofo".to_string(),
        })
        .expect("multi-file Result[Struct, str] should compile");
    let (mut mod_exec, mod_buf) = build_buffered_execution_service();
    mod_exec
        .execute_program(ExecuteProgramRequest {
            instructions: program_to_instructions(mod_compiled.program),
        })
        .expect("multi-file Result[Struct, str] should run");
    assert_eq!(mod_buf.lines(), vec!["7"]);
}

#[test]
fn test_result_static_and_runtime_errors() {
    let static_cases = vec![
        ("r: Result[int, str] = Ok(\"bad\")", "expected 'Result[int, str]', got 'Ok[str]'"),
        ("r: Result[int, str] = Err(123)", "expected 'Result[int, str]', got 'Err[int]'"),
        ("x: int = Ok(1)", "expected 'int', got 'Ok[int]'"),
        ("b: bool = is_okf(1)", "Invalid argument type for is_okf(): expected 'Result[T, E]', got 'int'."),
        ("b: bool = is_errf(\"x\")", "Invalid argument type for is_errf(): expected 'Result[T, E]', got 'str'."),
        ("n: int = unwrap_okf(42)", "Invalid argument type for unwrap_okf(): expected 'Result[T, E]', got 'int'."),
        ("s: str = unwrap_errf(42)", "Invalid argument type for unwrap_errf(): expected 'Result[T, E]', got 'int'."),
        ("r: Result[str, str] = try_readf(1)", "Invalid argument type for try_readf(): expected 'str', got 'int'."),
        ("r: Result[int, str] = try_intf(1)", "Invalid argument type for try_intf(): expected 'str', got 'int'."),
        ("r: Result[int, str] = Ok(1)\nx: int = unwrap_okf(r, \"bad\")", "Invalid default type for unwrap_okf(): expected 'int', got 'str'."),
        ("r: Result[int, str] = Ok(1)\nif is_okf(r):\n    printf(unwrap_errf(r))", "narrowed to Ok[...]"),
        ("r: Result[int, str] = Err(\"e\")\nif is_errf(r):\n    printf(unwrap_okf(r))", "narrowed to Err[...]"),
        ("r: Result[int, str] = Err(\"e\")\nif is_okf(r):\n    printf(\"ok\")\nelse:\n    printf(unwrap_okf(r))", "narrowed to Err[...]"),
        ("def f(r: Result[int, str]) -> int:\n    if is_okf(r):\n        return 0\n    return unwrap_okf(r)", "narrowed to Err[...]"),
        ("x: int = unwrap_okf(Err(\"bad\"))", "Cannot call unwrap_okf() on Err[...] without a default."),
        ("s: str = unwrap_errf(Ok(1))", "Cannot call unwrap_errf() on Ok[...]."),
    ];

    for (src, expected_msg) in static_cases {
        let err = run_source_captured(src).expect_err("invalid Result usage must fail statically");
        assert!(
            err.to_string().contains(expected_msg),
            "source `{}` produced `{}` without `{}`",
            src,
            err,
            expected_msg
        );
    }

    let runtime_ok_err = run_source_captured("r: Result[int, str] = Err(\"boom\")\nprintf(unwrap_okf(r))")
        .expect_err("unchecked unwrap_okf on Err must raise ValueError");
    assert_eq!(
        runtime_ok_err.to_string(),
        "Execution Error: ValueError: called unwrap_okf() on Err(boom)"
    );

    let runtime_err_ok = run_source_captured("r: Result[int, str] = Ok(99)\nprintf(unwrap_errf(r))")
        .expect_err("unchecked unwrap_errf on Ok must raise ValueError");
    assert_eq!(
        runtime_err_ok.to_string(),
        "Execution Error: ValueError: called unwrap_errf() on Ok(99)"
    );
}

#[test]
fn test_struct_methods_contracts_invariants_and_imports() {
    let dir = TempTestDir::new("struct_methods");
    dir.write(
        "vec2.mofo",
        "\
struct Vec2:
    x: float
    y: float
    tags: list[str]
    requires x >= 0.0 and y >= 0.0
    requires lenf(tags) <= 2

    def scale(self, k: float):
        requires k > 0.0
        self.x *= k
        self.y *= k

    def add_tag(self, label: str):
        appendf(self.tags, label)

    def manhattan(self) -> float:
        ensures result >= 0.0
        return self.x + self.y

    def scaled_manhattan(self, k: float) -> float:
        self.scale(k)
        return self.manhattan()

origin_v: Vec2 = Vec2(1.0, 2.0, [])
",
    );
    let main_file = dir.write(
        "main.mofo",
        "\
import vec2
from vec2 import Vec2

v: Vec2 = Vec2(2.0, 3.0, [\"a\"])
printf(v.scaled_manhattan(2.0))
v.add_tag(\"b\")
printf(v.tags)
printf(vec2.origin_v.manhattan())

def test_vec2_methods():
    p: Vec2 = Vec2(1.5, 2.5, [])
    p.scale(2.0)
    assertf(p.x == 3.0 and p.y == 5.0)
    assertf(p.manhattan() == 8.0)
",
    );

    let bin = env!("CARGO_BIN_EXE_mofo");
    let run_out = Command::new(bin)
        .arg("--json")
        .arg(&main_file)
        .output()
        .expect("run struct methods program");
    assert!(
        run_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(
        stdout.contains("\"output\":[\"10.0\",\"['a', 'b']\",\"3.0\"]"),
        "unexpected stdout: {}",
        stdout
    );

    let test_out = Command::new(bin)
        .arg("--json")
        .arg("test")
        .arg(&main_file)
        .output()
        .expect("run mofo test on struct methods");
    assert!(
        test_out.status.success(),
        "mofo test failed: stdout={}",
        String::from_utf8_lossy(&test_out.stdout)
    );
}

#[test]
fn test_struct_method_static_and_runtime_errors() {
    let static_cases = vec![
        (
            "struct S:\n    x: int\n    def bad():\n        pass",
            "Struct method 'S.bad()' must take 'self' as its first parameter.",
        ),
        (
            "struct S:\n    x: int\n    def x(self) -> int:\n        return self.x",
            "Method 'x' in struct 'S' conflicts with a field of the same name.",
        ),
        (
            "struct S:\n    x: int\n    def dup(self):\n        pass\n    def dup(self):\n        pass",
            "Duplicate method 'dup' in struct 'S'.",
        ),
        (
            "struct S:\n    x: int\ns: S = S(1)\ns.missing()",
            "Struct 'S' has no method 'missing'.",
        ),
        (
            "struct S:\n    x: int\n    def get(self, a: int) -> int:\n        return self.x + a\ns: S = S(1)\nprintf(s.get())",
            "S.get() expected 1 argument(s), got 0.",
        ),
        (
            "struct S:\n    x: int\n    def get(self, a: int) -> int:\n        return self.x + a\ns: S = S(1)\nprintf(s.get(\"bad\"))",
            "Type mismatch for variable 'a': expected 'int', got 'str'.",
        ),
        (
            "struct S:\n    x: int\n    def inc(self):\n        self.x += 1\ns: S = S(1)\ny: int = s.inc()",
            "Function 'inc()' does not return a value.",
        ),
        (
            "struct S:\n    x: int\n    def bad_ret(self) -> int:\n        if self.x > 0:\n            return self.x",
            "S.bad_ret() may exit without returning a value of type 'int'.",
        ),
        (
            "s: str = \"abc\"\ns.upper()",
            "Unsupported method call '.upper()' on type 'str'",
        ),
    ];

    for (src, expected_msg) in static_cases {
        let err = run_source_captured(src).expect_err("invalid method usage must fail statically");
        assert!(
            err.to_string().contains(expected_msg),
            "source `{}` produced `{}` without `{}`",
            src,
            err,
            expected_msg
        );
    }

    let req_err = run_source_captured(
        "struct S:\n    x: int\n    def add(self, n: int):\n        requires n > 0\n        self.x += n\ns: S = S(1)\ns.add(0)",
    )
    .expect_err("violating method requires must raise PreconditionError");
    assert!(req_err.to_string().contains("PreconditionError"));

    let ens_err = run_source_captured(
        "struct S:\n    x: int\n    def calc(self) -> int:\n        ensures result > 10\n        return self.x\ns: S = S(3)\nprintf(s.calc())",
    )
    .expect_err("violating method ensures must raise PostconditionError");
    assert!(ens_err.to_string().contains("PostconditionError"));

    // Invariant violation caused by mutating list field via appendf inside a method:
    let inv_err = run_source_captured(
        "struct Bag:\n    items: list[int]\n    requires lenf(items) <= 1\n    def push(self, v: int):\n        appendf(self.items, v)\nb: Bag = Bag([1])\nb.push(2)",
    )
    .expect_err("mutating list field past invariant inside method must raise PreconditionError");
    assert!(inv_err.to_string().contains("PreconditionError"));
}

#[test]
fn test_enum_sum_types_exhaustive_match_and_imports() {
    let dir = TempTestDir::new("enum_match");
    dir.write(
        "shapes.mofo",
        "\
enum Color:
    Red
    Green
    Blue

enum Shape:
    Point
    Circle(float)
    Rect(float, float)

def area(s: Shape) -> float:
    match s:
        case Shape.Point:
            return 0.0
        case Shape.Circle(r):
            return 3.0 * r * r
        case Shape.Rect(w, h):
            return w * h
",
    );
    let main_file = dir.write(
        "main.mofo",
        "\
from shapes import Color, Shape, area

c: Color = Color.Green
s1: Shape = Shape.Circle(2.0)
s2: Shape = Shape.Rect(3.0, 5.0)
printf(c)
printf(s1)
printf(c == Color.Green)
printf(area(Shape.Point))
printf(area(s1))
printf(area(s2))

def describe_opt(o: Option[int]) -> str:
    match o:
        case Some(v):
            return formatf(\"some:{}\", v)
        case None:
            return \"none\"

def describe_res(r: Result[int, str]) -> str:
    match r:
        case Ok(v):
            return formatf(\"ok:{}\", v)
        case Err(e):
            return formatf(\"err:{}\", e)

def classify_int(n: int) -> str:
    match n:
        case -1:
            return \"neg_one\"
        case 0:
            return \"zero\"
        case _:
            return \"other\"

printf(describe_opt(11))
printf(describe_opt(None))
printf(describe_res(Ok(7)))
printf(describe_res(Err(\"boom\")))
printf(classify_int(-1))
printf(classify_int(9))

def test_match_bool_str_and_loops():
    flag: bool = True
    out: str = \"\"
    match flag:
        case True:
            out = \"yes\"
        case False:
            out = \"no\"
    assertf(out == \"yes\")

    total: int = 0
    for i in rangef(4):
        match i:
            case 2:
                continue
            case _:
                total += i
    assertf(total == 4)
",
    );

    let bin = env!("CARGO_BIN_EXE_mofo");
    let run_out = Command::new(bin)
        .arg("--json")
        .arg(&main_file)
        .output()
        .expect("run enum/match program");
    assert!(
        run_out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(
        stdout.contains("\"output\":[\"__m0__Color.Green\",\"__m0__Shape.Circle(2.0)\",\"True\",\"0.0\",\"12.0\",\"15.0\",\"some:11\",\"none\",\"ok:7\",\"err:boom\",\"neg_one\",\"other\"]"),
        "unexpected stdout: {}",
        stdout
    );

    let test_out = Command::new(bin)
        .arg("--json")
        .arg("test")
        .arg(&main_file)
        .output()
        .expect("run mofo test on enum/match");
    assert!(
        test_out.status.success(),
        "mofo test failed: stdout={}",
        String::from_utf8_lossy(&test_out.stdout)
    );
}

#[test]
fn test_enum_and_match_static_errors() {
    let cases = vec![
        (
            "enum E:\n    A\n    B\nx: E = E.A\nmatch x:\n    case E.A:\n        pass",
            "Non-exhaustive match on enum 'E': missing variant(s) B.",
        ),
        (
            "enum E:\n    A\n    A",
            "Duplicate variant 'A' in enum 'E'.",
        ),
        (
            "struct S:\n    x: int\nenum S:\n    A",
            "Duplicate type definition 'S'.",
        ),
        (
            "enum E:\n    A(int)\nx: E = E.A",
            "E.A() expects 1 argument(s), got 0.",
        ),
        (
            "enum E:\n    A\nx: E = E.A(1)",
            "E.A() expected 0 argument(s), got 1.",
        ),
        (
            "enum E:\n    A(int)\nx: E = E.A(\"bad\")",
            "Type mismatch for argument 1 of E.A: expected 'int', got 'str'.",
        ),
        (
            "enum E:\n    A(int, int)\nx: E = E.A(1, 2)\nmatch x:\n    case E.A(a, a):\n        pass",
            "Duplicate binding 'a' in match pattern.",
        ),
        (
            "enum E:\n    A\nx: E = E.A\nmatch x:\n    case E.A:\n        pass\n    case E.A:\n        pass",
            "Duplicate match arm for 'E.A'.",
        ),
        (
            "enum E:\n    A\nx: E = E.A\nmatch x:\n    case _:\n        pass\n    case E.A:\n        pass",
            "Unreachable match arm after wildcard 'case _:'.",
        ),
        (
            "o: Option[int] = 1\nmatch o:\n    case Some(v):\n        printf(v)",
            "Non-exhaustive match on 'Option[int]': missing None.",
        ),
        (
            "r: Result[int, str] = Ok(1)\nmatch r:\n    case Ok(v):\n        printf(v)",
            "Non-exhaustive match on 'Result[int, str]': missing Err(...).",
        ),
        (
            "b: bool = True\nmatch b:\n    case True:\n        pass",
            "Non-exhaustive match on 'bool': missing True/False",
        ),
        (
            "n: int = 1\nmatch n:\n    case 1:\n        pass",
            "Non-exhaustive match on 'int': add a wildcard 'case _:' arm.",
        ),
        (
            "s: str = \"a\"\nmatch s:\n    case \"a\":\n        pass",
            "Non-exhaustive match on 'str': add a wildcard 'case _:' arm.",
        ),
        (
            "def f(x: float):\n    match x:\n        case _:\n            pass",
            "Match subject type 'float' does not support pattern matching",
        ),
    ];

    for (src, expected_msg) in cases {
        let err = run_source_captured(src).expect_err("invalid enum/match must fail statically");
        assert!(
            err.to_string().contains(expected_msg),
            "source `{}` produced `{}` without `{}`",
            src,
            err,
            expected_msg
        );
    }
}

#[test]
fn test_bytecode_vm_and_tree_walk_parity() {
    let programs = vec![
        // Short-circuit logic & chained comparisons
        "\
printf(0 and (1 // 0))
printf(\"ok\" or (1 // 0))
printf(1 < 2 < 3)
printf(1 < 3 < (1 // 0))
",
        // Recursion + contracts + return from match arm with bindings
        "\
enum Expr:
    Num(int)
    Add(int, int)

def eval_e(e: Expr) -> int:
    ensures result >= 0
    match e:
        case Expr.Num(n):
            return n
        case Expr.Add(a, b):
            return a + b

def fib(n: int) -> int:
    requires n >= 0
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

printf(eval_e(Expr.Num(5)))
printf(eval_e(Expr.Add(3, 4)))
printf(fib(7))
",
        // Nested loops, iterators, break/continue inside match bindings, early return
        "\
def find_val(items: list[Option[int]]) -> int:
    total: int = 0
    for item in items:
        match item:
            case Some(v):
                if v == 0:
                    continue
                if v < 0:
                    break
                total += v
            case None:
                continue
    return total

printf(find_val([1, None, 0, 2, 3, -1, 100]))

def first_pair_sum(limit: int) -> int:
    for i in rangef(limit):
        for j in rangef(limit):
            if i + j == 5:
                return i * 10 + j
    return -1

printf(first_pair_sum(5))
",
        // Structs, invariants, methods, dict/list compound assignment, slicing
        "\
struct Counter:
    val: int
    requires val >= 0
    def add(self, delta: int) -> int:
        requires delta >= 0
        ensures result >= 0
        self.val += delta
        return self.val

c: Counter = Counter(2)
printf(c.add(5))
printf(c.val)
xs: list[int] = [10, 20, 30, 40]
xs[1] += 5
printf(xs[1:4:2])
d: dict[str, int] = {\"a\": 1, \"b\": 2}
d[\"a\"] += 9
for k in d:
    printf(formatf(\"{}:{}\", k, d[k]))
",
        // Option & Result matching
        "\
def parse_double(s: str) -> Result[int, str]:
    r: Result[int, str] = try_intf(s)
    match r:
        case Ok(n):
            return Ok(n * 2)
        case Err(msg):
            return Err(msg)

printf(parse_double(\"21\"))
printf(is_errf(parse_double(\"nope\")))
",
    ];

    use mofo_language::compiler::helpers::dtos::CompileSourceRequest;
    let compiler = build_in_memory_compile_service(HashMap::new());
    for (idx, src) in programs.iter().enumerate() {
        let compiled = compiler
            .compile_source(CompileSourceRequest {
                source: (*src).to_string(),
            })
            .unwrap_or_else(|e| panic!("parity program {} failed to compile: {}", idx, e));
        let instructions = program_to_instructions(compiled.program);

        let (mut vm_exec, vm_buf) = build_buffered_execution_service();
        let vm_res = vm_exec.execute_program(ExecuteProgramRequest {
            instructions: instructions.clone(),
        });

        let (mut tw_exec, tw_buf) = build_buffered_execution_service();
        let tw_res = tw_exec.execute_program_tree_walk(ExecuteProgramRequest { instructions });

        assert_eq!(vm_res.is_ok(), tw_res.is_ok(), "program {} status mismatch", idx);
        assert_eq!(
            vm_buf.lines(),
            tw_buf.lines(),
            "program {} stdout mismatch",
            idx
        );
    }

    // Error parity checks (invariant failure, contract failure, key error)
    let error_cases = vec![
        "struct Pos:\n    x: int\n    requires x > 0\np: Pos = Pos(0)",
        "def f(x: int) -> int:\n    requires x > 0\n    return x\nprintf(f(-1))",
        "def g(x: int) -> int:\n    ensures result > 10\n    return x\nprintf(g(2))",
        "d: dict[str, int] = {}\nd[\"missing\"] += 1",
    ];
    for (idx, src) in error_cases.iter().enumerate() {
        let compiled = compiler
            .compile_source(CompileSourceRequest {
                source: (*src).to_string(),
            })
            .unwrap_or_else(|e| panic!("error parity program {} failed to compile: {}", idx, e));
        let instructions = program_to_instructions(compiled.program);

        let (mut vm_exec, _) = build_buffered_execution_service();
        let vm_err = vm_exec
            .execute_program(ExecuteProgramRequest {
                instructions: instructions.clone(),
            })
            .expect_err("VM must raise runtime error");

        let (mut tw_exec, _) = build_buffered_execution_service();
        let tw_err = tw_exec
            .execute_program_tree_walk(ExecuteProgramRequest { instructions })
            .expect_err("TreeWalk must raise runtime error");

        assert_eq!(
            vm_err.error_type(),
            tw_err.error_type(),
            "error type mismatch for case {}: vm={:?} tw={:?}",
            idx,
            vm_err,
            tw_err
        );
    }

    // Flat stack VM enforces MAX_RECURSION_DEPTH iteratively with zero OS stack recursion.
    let inf_compiled = compiler
        .compile_source(CompileSourceRequest {
            source: "def inf(n: int) -> int:\n    return inf(n + 1)\nprintf(inf(0))".to_string(),
        })
        .expect("infinite recursion program should compile");
    let (mut vm_exec, _) = build_buffered_execution_service();
    let rec_err = vm_exec
        .execute_program(ExecuteProgramRequest {
            instructions: program_to_instructions(inf_compiled.program),
        })
        .expect_err("VM must catch infinite recursion cleanly");
    assert_eq!(rec_err.error_type(), "RecursionError");
}

#[test]
fn test_bytecode_compiler_flat_layout_and_disasm() {
    use mofo_language::compiler::helpers::dtos::CompileSourceRequest;
    use mofo_language::runtime::services::bytecode_compiler::BytecodeCompiler;

    let compiler = build_in_memory_compile_service(HashMap::new());
    let compiled = compiler
        .compile_source(CompileSourceRequest {
            source: "\
struct Boxed:
    n: int
    requires n >= 0

def add(a: int, b: int) -> int:
    ensures result == a + b
    return a + b

b: Boxed = Boxed(1)
printf(add(b.n, 2))
"
            .to_string(),
        })
        .expect("compile should succeed");
    let instructions = program_to_instructions(compiled.program);
    let program = BytecodeCompiler::compile(&instructions).expect("bytecode compile should succeed");

    // Constant deduplication & flat label generation
    assert!(program.labels.iter().any(|l| l.name == "main"));
    assert!(program.labels.iter().any(|l| l.name == "fn add"));
    assert!(program.labels.iter().any(|l| l.name == "invariant Boxed"));

    let disasm = program.disassemble();
    assert!(disasm.contains("DEF_STRUCT"), "disasm={}", disasm);
    assert!(disasm.contains("DEF_FN"), "disasm={}", disasm);
    assert!(disasm.contains("CHECK_ENSURES #1"), "disasm={}", disasm);
    assert!(disasm.contains("CHECK_INVARIANT #1"), "disasm={}", disasm);
    assert!(disasm.contains("HALT"), "disasm={}", disasm);
}

#[test]
fn test_bytecode_vm_field_invariant_rollback_and_repl_unwind() {
    use mofo_language::cli::runner::run_repl_session;

    let src = "\
struct Pos:
    x: int
    requires x > 0
p: Pos = Pos(5)
p.x = -1
";
    let err = run_source_captured(src).expect_err("invariant failure expected");
    assert!(err.to_string().contains("PreconditionError"));

    // REPL must cleanly unwind frames, match scopes, and iterators after a runtime error.
    let script = "\
struct Pos:
    x: int
    requires x > 0

p: Pos = Pos(5)
def boom(o: Option[int]) -> int:
    match o:
        case Some(v):
            return 10 // v
        case None:
            return 0

boom(0)
p.x = -9
printf(p.x)
printf(boom(2))
quit
";
    let (mut exec_service, buf) = build_buffered_execution_service();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    run_repl_session(
        std::io::Cursor::new(script.as_bytes()),
        &mut out,
        &mut err_out,
        &mut exec_service,
    )
    .expect("REPL should recover cleanly");

    assert_eq!(buf.lines(), vec!["5", "5"]);
    let errs = String::from_utf8_lossy(&err_out);
    assert!(errs.contains("ZeroDivisionError"), "err_out={}", errs);
    assert!(errs.contains("PreconditionError"), "err_out={}", errs);
}

#[test]
fn test_cli_disasm_human_and_json() {
    let dir = TempTestDir::new("cli_disasm");
    let file = dir.write(
        "prog.mofo",
        "x: int = 2 + 3\nprintf(x)\n",
    );
    let bin = env!("CARGO_BIN_EXE_mofo");

    let human = Command::new(bin)
        .arg("disasm")
        .arg(&file)
        .output()
        .expect("run mofo disasm");
    assert!(human.status.success());
    let human_stdout = String::from_utf8_lossy(&human.stdout);
    assert!(human_stdout.contains("main:"));
    assert!(human_stdout.contains("BINARY Add"));
    assert!(human_stdout.contains("PRINT"));
    assert!(human_stdout.contains("HALT"));

    let json = Command::new(bin)
        .arg("--json")
        .arg("disasm")
        .arg(&file)
        .output()
        .expect("run mofo --json disasm");
    assert!(json.status.success());
    let json_stdout = String::from_utf8_lossy(&json.stdout);
    assert!(json_stdout.contains("\"ok\":true,\"command\":\"disasm\""), "{}", json_stdout);
    assert!(json_stdout.contains("\"instructions\":["), "{}", json_stdout);
    assert!(json_stdout.contains("\"constants\":[\"2\",\"3\"]"), "{}", json_stdout);

    let bad_ext = Command::new(bin)
        .arg("--json")
        .arg("disasm")
        .arg("nope.txt")
        .output()
        .expect("run mofo --json disasm bad ext");
    assert!(!bad_ext.status.success());
    let bad_stdout = String::from_utf8_lossy(&bad_ext.stdout);
    assert!(bad_stdout.contains("\"ok\":false,\"command\":\"disasm\""), "{}", bad_stdout);
}

#[test]
fn test_repl_struct_enum_and_multiline_persistence() {
    use mofo_language::cli::runner::run_repl_session;

    let script = "\
struct Point:
    x: int
    y: int
    requires x >= 0
    def move(self, dx: int) -> int:
        self.x += dx
        return self.x

p: Point = Point(1, 2)
p.move(4)
p.y
enum Shape:
    Dot
    Circle(float)

def describe(s: Shape) -> str:
    match s:
        case Shape.Dot:
            return \"dot\"
        case Shape.Circle(r):
            return formatf(\"circle:{}\", r)

describe(Shape.Dot)
describe(Shape.Circle(3.0))
nums: list[int] = [
    10,
    20,
]
lenf(nums)
scores: dict[str, int] = {
    \"a\":
        1,
    \"b\": 2,
}
scores[\"a\"] + scores[\"b\"]
msg: str = \"hi \\\"world\\\": \"
msg + \"ok\"
struct Point:
    x: int
    y: int
    def sum(self) -> int:
        return self.x + self.y + 100

q: Point = Point(2, 3)
q.sum()
quit
";
    let (mut exec_service, buf) = build_buffered_execution_service();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    run_repl_session(
        std::io::Cursor::new(script.as_bytes()),
        &mut out,
        &mut err_out,
        &mut exec_service,
    )
    .expect("REPL session should succeed");

    let errs = String::from_utf8_lossy(&err_out);
    assert!(errs.is_empty(), "unexpected REPL errors: {}", errs);
    assert_eq!(
        buf.lines(),
        vec!["5", "2", "dot", "circle:3.0", "2", "3", "hi \"world\": ok", "105"]
    );
}

#[test]
fn test_cli_test_filter_human_json_and_errors() {
    let dir = TempTestDir::new("cli_test_filter");
    let suite = dir.write(
        "suite.mofo",
        "\
def test_math_add():
    assertf(1 + 2 == 3)

def test_math_mul():
    assertf(2 * 3 == 6)

def test_failing_case():
    assertf(False, \"should be filtered out\")
",
    );
    let suite_str = suite.to_str().expect("utf8 temp path");
    let bin = env!("CARGO_BIN_EXE_mofo");

    // Human mode with `--filter` after path (failing test filtered out -> exit 0)
    let human = Command::new(bin)
        .args(["test", suite_str, "--filter", "math"])
        .output()
        .expect("run mofo test --filter");
    assert!(
        human.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&human.stdout),
        String::from_utf8_lossy(&human.stderr)
    );
    let human_stdout = String::from_utf8_lossy(&human.stdout);
    assert!(human_stdout.contains("test_math_add"), "{}", human_stdout);
    assert!(human_stdout.contains("test_math_mul"), "{}", human_stdout);
    assert!(!human_stdout.contains("test_failing_case"), "{}", human_stdout);
    assert!(
        human_stdout.contains("Test summary: 2 passed, 0 failed, 2 total (1 filtered out)."),
        "{}",
        human_stdout
    );

    // JSON mode with `--filter=<substring>` before path
    let json = Command::new(bin)
        .args(["--json", "test", "--filter=add", suite_str])
        .output()
        .expect("run mofo --json test --filter=add");
    assert!(json.status.success());
    let json_stdout = String::from_utf8_lossy(&json.stdout);
    assert!(
        json_stdout.contains("\"summary\":{\"total\":1,\"passed\":1,\"failed\":0}"),
        "{}",
        json_stdout
    );
    assert!(json_stdout.contains("\"filter\":\"add\""), "{}", json_stdout);
    assert!(json_stdout.contains("\"filtered_out\":2"), "{}", json_stdout);

    // Filter matching zero tests succeeds with helpful message and metadata
    let zero_human = Command::new(bin)
        .args(["test", suite_str, "--filter", "no_such_test"])
        .output()
        .expect("run zero-match filter");
    assert!(zero_human.status.success());
    let zero_stdout = String::from_utf8_lossy(&zero_human.stdout);
    assert!(
        zero_stdout.contains("No tests matched filter 'no_such_test'."),
        "{}",
        zero_stdout
    );
    assert!(
        zero_stdout.contains("Test summary: 0 passed, 0 failed, 0 total (3 filtered out)."),
        "{}",
        zero_stdout
    );

    // Unfiltered JSON reports filter: null and filtered_out: 0
    let unfiltered = Command::new(bin)
        .args(["--json", "test", suite_str])
        .output()
        .expect("run unfiltered json test");
    assert!(!unfiltered.status.success());
    let unfiltered_stdout = String::from_utf8_lossy(&unfiltered.stdout);
    assert!(
        unfiltered_stdout.contains("\"filter\":null,\"filtered_out\":0"),
        "{}",
        unfiltered_stdout
    );

    // CLI error cases: missing value, empty value, duplicate --filter
    for bad_args in [
        vec!["--json", "test", "--filter"],
        vec!["--json", "test", "--filter="],
        vec!["--json", "test", "--filter", "a", "--filter", "b"],
    ] {
        let out = Command::new(bin)
            .args(&bad_args)
            .output()
            .expect("run invalid filter args");
        assert!(!out.status.success(), "args={:?}", bad_args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("\"ok\":false,\"command\":\"test\""),
            "args={:?} stdout={}",
            bad_args,
            stdout
        );
    }
}

#[test]
fn test_bytecode_runtime_spans_and_tracebacks() {
    use mofo_language::compiler::helpers::dtos::CompileSourceRequest;
    use mofo_language::runtime::services::bytecode_compiler::BytecodeCompiler;

    let compiler = build_in_memory_compile_service(HashMap::new());
    let compiled = compiler
        .compile_source(CompileSourceRequest {
            source: "\
def inner(d: int) -> int:
    return 10 // d

def outer(x: int) -> int:
    return inner(x)

printf(outer(0))
"
            .to_string(),
        })
        .expect("compile should succeed");
    let bytecode = BytecodeCompiler::compile(&program_to_instructions(compiled.program))
        .expect("bytecode compile should succeed");
    assert_eq!(bytecode.code.len(), bytecode.spans.len());

    let dir = TempTestDir::new("vm_traceback");
    let trace_file = dir.write(
        "trace.mofo",
        "\
def inner(d: int) -> int:
    return 10 // d

def outer(x: int) -> int:
    return inner(x)

printf(outer(0))
",
    );
    let bin = env!("CARGO_BIN_EXE_mofo");

    // Human mode stderr includes faulting line:col and ordered traceback
    let human = Command::new(bin)
        .arg(&trace_file)
        .output()
        .expect("run trace.mofo");
    assert!(!human.status.success());
    let stderr = String::from_utf8_lossy(&human.stderr);
    assert!(
        stderr.contains("Execution Error at 2:5: ZeroDivisionError"),
        "stderr={}",
        stderr
    );
    assert!(
        stderr.contains("Traceback (most recent call last):"),
        "stderr={}",
        stderr
    );
    assert!(stderr.contains("at <main> (line 7, col 1)"), "stderr={}", stderr);
    assert!(stderr.contains("at outer (line 5, col 5)"), "stderr={}", stderr);
    assert!(stderr.contains("at inner (line 2, col 5)"), "stderr={}", stderr);

    // JSON mode stdout includes line, column, and structured traceback array
    let json = Command::new(bin)
        .arg("--json")
        .arg(&trace_file)
        .output()
        .expect("run --json trace.mofo");
    assert!(!json.status.success());
    assert!(json.stderr.is_empty());
    let json_stdout = String::from_utf8_lossy(&json.stdout);
    assert!(
        json_stdout.contains("\"line\":2,\"column\":5"),
        "json={}",
        json_stdout
    );
    assert!(
        json_stdout.contains(
            "\"traceback\":[{\"name\":\"<main>\",\"line\":7,\"column\":1},{\"name\":\"outer\",\"line\":5,\"column\":5},{\"name\":\"inner\",\"line\":2,\"column\":5}]"
        ),
        "json={}",
        json_stdout
    );

    // Contract and struct invariant failures point to the exact contract line
    let contract_file = dir.write(
        "contract.mofo",
        "\
struct Pos:
    x: int
    requires x > 0

p: Pos = Pos(0)
",
    );
    let contract_json = Command::new(bin)
        .arg("--json")
        .arg(&contract_file)
        .output()
        .expect("run --json contract.mofo");
    assert!(!contract_json.status.success());
    let contract_stdout = String::from_utf8_lossy(&contract_json.stdout);
    assert!(
        contract_stdout.contains("\"error_type\":\"PreconditionError\"")
            && contract_stdout.contains("\"line\":3,\"column\":14")
            && contract_stdout.contains("{\"name\":\"Pos\",\"line\":3,\"column\":14}"),
        "json={}",
        contract_stdout
    );

    // mofo test captures traceback from test function into helper
    let test_file = dir.write(
        "tb_test.mofo",
        "\
def helper():
    assertf(False, \"nope\")

def test_calls_helper():
    helper()
",
    );
    let test_json = Command::new(bin)
        .args(["--json", "test", test_file.to_str().expect("utf8 path")])
        .output()
        .expect("run --json test tb_test.mofo");
    assert!(!test_json.status.success());
    let test_stdout = String::from_utf8_lossy(&test_json.stdout);
    assert!(
        test_stdout.contains("\"line\":2,\"column\":5")
            && test_stdout.contains(
                "\"traceback\":[{\"name\":\"test_calls_helper\",\"line\":5,\"column\":5},{\"name\":\"helper\",\"line\":2,\"column\":5}]"
            ),
        "json={}",
        test_stdout
    );

    let test_human = Command::new(bin)
        .args(["test", test_file.to_str().expect("utf8 path")])
        .output()
        .expect("run test tb_test.mofo");
    assert!(!test_human.status.success());
    let test_human_out = String::from_utf8_lossy(&test_human.stdout);
    assert!(
        test_human_out.contains("[AssertionError at 2:5]")
            && test_human_out.contains("at test_calls_helper (line 5, col 5)")
            && test_human_out.contains("at helper (line 2, col 5)"),
        "stdout={}",
        test_human_out
    );
}

#[test]
fn test_lexical_match_scoping_and_fast_local_slots() {
    use mofo_language::compiler::helpers::dtos::CompileSourceRequest;
    use mofo_language::runtime::services::bytecode_compiler::BytecodeCompiler;

    let src = "\
g: int = 100

def compute(items: list[Option[int]], factor: int) -> int:
    ensures result >= 0
    acc: int = 0
    for i in rangef(lenf(items)):
        opt: Option[int] = items[i]
        match opt:
            case Some(v):
                acc += v * factor
                factor += 1
            case None:
                acc += factor
    g += acc
    return acc

def shadow_test(o: Option[int]) -> int:
    x: int = 10
    match o:
        case Some(x):
            return x + 1000
        case None:
            return x

def keep_outer_after_shadow(o: Option[int]) -> int:
    x: int = 7
    out: int = 0
    match o:
        case Some(x):
            out = x * 2
        case None:
            out = 0
    return out + x

enum Tag:
    One

struct Holder:
    n: int
    def read(self, opt: Option[int]) -> int:
        base: int = self.n
        match opt:
            case Some(v):
                return base + v
            case None:
                return base

def local_shadows_enum() -> int:
    Tag: Holder = Holder(42)
    return Tag.n

printf(compute([1, None, 2], 3))
printf(g)
printf(shadow_test(5))
printf(shadow_test(None))
printf(keep_outer_after_shadow(6))
h: Holder = Holder(20)
printf(h.read(9))
printf(h.read(None))
printf(Tag.One)
printf(local_shadows_enum())
";

    let compiler = build_in_memory_compile_service(HashMap::new());
    let compiled = compiler
        .compile_source(CompileSourceRequest {
            source: src.to_string(),
        })
        .expect("program should compile");
    let instructions = program_to_instructions(compiled.program);

    // Verify bytecode uses frame-indexed local slots for functions and methods
    let bytecode = BytecodeCompiler::compile(&instructions).expect("bytecode compile should succeed");
    let disasm = bytecode.disassemble();
    assert!(disasm.contains("LOAD_LOCAL #"), "disasm={}", disasm);
    assert!(disasm.contains("DECLARE_LOCAL #"), "disasm={}", disasm);
    assert!(disasm.contains("STORE_LOCAL #"), "disasm={}", disasm);
    assert!(disasm.contains("INIT_RANGE_LOCAL #"), "disasm={}", disasm);
    let compute_fn = bytecode
        .functions
        .iter()
        .find(|f| f.name == "compute")
        .expect("compute fn metadata");
    assert!(compute_fn.local_count >= 6, "compute={:?}", compute_fn);
    assert!(compute_fn.result_slot.is_some(), "compute={:?}", compute_fn);

    // Verify exact parity between fast local-slot VM and fixed block-scope tree-walker
    let (mut vm_exec, vm_buf) = build_buffered_execution_service();
    vm_exec
        .execute_program(ExecuteProgramRequest {
            instructions: instructions.clone(),
        })
        .expect("VM execution should succeed");

    let (mut tw_exec, tw_buf) = build_buffered_execution_service();
    tw_exec
        .execute_program_tree_walk(ExecuteProgramRequest { instructions })
        .expect("tree-walk execution should succeed");

    let expected = vec!["15", "115", "1005", "10", "19", "29", "20", "Tag.One", "42"];
    assert_eq!(vm_buf.lines(), expected);
    assert_eq!(tw_buf.lines(), expected);
}

#[test]
fn test_repl_persistent_static_type_checking_and_atomic_rollback() {
    let script = "\
x: int = 10
x = \"oops\"
x
opt: Option[int] = 4
opt + 1
if opt != None:
    printf(opt + 1)

enum Light:
    Red
    Green

l: Light = Light.Red
match l:
    case Light.Red:
        printf(\"stop\")

bad: int = 10 // 0
bad
enum Dup:
    A
enum Dup:
    B

def f(n: int) -> int:
    return n + 1

def f(s: str) -> str:
    return s + \"!\"

f(\"ok\")
quit
";
    let (mut exec_service, buf) = build_buffered_execution_service();
    let mut out = Vec::new();
    let mut err_out = Vec::new();
    run_repl_session(
        std::io::Cursor::new(script.as_bytes()),
        &mut out,
        &mut err_out,
        &mut exec_service,
    )
    .expect("REPL session should complete cleanly");

    assert_eq!(buf.lines(), vec!["10", "5", "ok!"]);
    let errs = String::from_utf8_lossy(&err_out);
    assert!(
        errs.contains("Type mismatch for variable 'x': expected 'int', got 'str'."),
        "errs={}",
        errs
    );
    assert!(errs.contains("Option[int]"), "errs={}", errs);
    assert!(
        errs.contains("Non-exhaustive match on enum 'Light': missing variant(s) Green."),
        "errs={}",
        errs
    );
    assert!(errs.contains("ZeroDivisionError"), "errs={}", errs);
    assert!(
        errs.contains("Undefined variable 'bad'."),
        "errs={}",
        errs
    );
    assert!(
        errs.contains("Duplicate type definition 'Dup'."),
        "errs={}",
        errs
    );
}
