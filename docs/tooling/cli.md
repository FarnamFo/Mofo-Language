# CLI & Static Checker (`mofo check`)

## Command Summary

| Command | Purpose | Exit Code |
| --- | --- | --- |
| `mofo` | Start the interactive REPL | `0` |
| `mofo <file.mofo> [args...]` | Compile, type-check, and execute a `.mofo` file with optional script `argsf()` | `0` / `1` |
| `mofo check <file.mofo>` | Lex, parse, and statically type-check without execution | `0` / `1` |
| `mofo disasm <file.mofo>` | Compile and print flat stack bytecode disassembly | `0` / `1` |
| `mofo test [path] [--filter <substring>]` | Discover and run matching `def test_*():` functions in isolation | `0` / `1` |
| `mofo --json <cmd>` | Output single-line structured JSON diagnostics/results | `0` / `1` |
| `mofo --version`, `-V` | Print `Mofo Language 0.6.0` | `0` |
| `mofo --help`, `-h` | Print CLI usage summary | `0` |

## Static Checking Without Execution (`mofo check`)

`mofo check <file.mofo>` runs the full front-end pipeline (`LexerService` → `ParserService` → `TypeCheckerService`) without executing side effects such as `printf`, `inputf`, or runtime loops.

It catches:
- Lexing errors (`UnexpectedCharacter`, `UnterminatedString`, `IndentationError`)
- Syntax errors (`ParseError`)
- Type mismatches, undeclared variables, unknown functions, arity errors, non-exhaustive return paths, non-`bool` contracts, statically `False` `requires`/`ensures` clauses, `rangef(..., 0)` zero steps, and constant out-of-bounds `ListLiteral` indices (`TypeError`)

Example:

```bash
mofo check path/to/program.mofo
```

All `.mofo` source files must use the `.mofo` extension.
