# Error Categories & Diagnostics

Every Mofo failure maps to a canonical `stage` and `error_type` returned by both human-readable stderr output and `--json` stdout diagnostics.

## Compile-Time Stages

| `stage` | `error_type` | Description |
| --- | --- | --- |
| `lex` | `UnexpectedCharacter` | Unrecognized token character at `line:column` |
| `lex` | `UnterminatedString` | String literal missing closing `"` |
| `lex` | `InvalidEscape` | Unrecognized backslash escape in string literal (allowed: `\n`, `\r`, `\t`, `\"`, `\\`) |
| `lex` | `IndentationError` | Tab indentation or invalid block indentation change |
| `parse` | `ParseError` | Syntax error, malformed declaration, or `requires`/`ensures` outside top of `def` |
| `typecheck` | `TypeError` | Type mismatch, undefined symbol, arity error, missing return, statically `False` contract, `rangef(..., 0)` zero step, or constant literal list out-of-bounds |

## Runtime Stage (`stage: "runtime"`)

| `error_type` | Description |
| --- | --- |
| `PreconditionError` | Violated `requires` clause on function entry |
| `PostconditionError` | Violated `ensures` clause on function `return` |
| `AssertionError` | Failed `assertf(...)` statement |
| `ZeroDivisionError` | Runtime `/`, `//`, `%`, or 3-arg `powf(..., 0)` division/modulo by zero |
| `IndexError` | Dynamic out-of-bounds index on `list[T]` or `str` |
| `KeyError` | Missing key lookup or compound update on `dict[K, V]` |
| `ValueError` | Invalid numeric conversion (`intf`, `floatf`), empty `minf`/`maxf`, zero `rangef` step, or negative base fractional power |
| `OverflowError` | Integer arithmetic overflow |
| `RecursionError` | Call stack exceeded maximum recursion depth (`64`) |
| `UndefinedVariable` / `UndefinedFunction` | Unbound name lookup during dynamic/REPL execution |
| `ArityMismatch` / `TypeMismatch` / `ReturnTypeMismatch` | Dynamic call/return type failure |
| `InputFailure` / `OutputFailure` | I/O stream failure (`inputf` EOF, etc.) |
| `IoError` | File read/write failure in `readf(...)` or `writef(...)` |

## Test & CLI Stages

| `stage` | `error_type` | Description |
| --- | --- | --- |
| `test` | `InvalidTestSignature` | `def test_*` function takes parameters or declares `-> return_type` |
| `io` | `IoError` / `SourceReadError` | Missing file, invalid test path, or unreadable `.mofo` file |
| `cli` | `CliUsageError` | Invalid CLI arguments, unknown flag, or missing `.mofo` extension |
