# AGENTS.md — Mofo Language Guide for AI Agents

This file is the canonical reference for AI coding agents writing `.mofo` programs or working on the Mofo Language compiler/runtime repository (`v0.6.0`).

---

## 1. Mofo Language Exact Specification

Mofo is a **statically typed**, **Python-inspired**, **indentation-scoped** interpreted language with built-in **design-by-contract** verification.

### Primitive & Generic Types
- `str` — UTF-8 string literal (`"hello"`; supports escapes `\n`, `\r`, `\t`, `\"`, `\\`)
- `int` — signed 64-bit integer (`42`, `-5`)
- `float` — 64-bit IEEE float (`3.14`)
- `bool` — boolean (`True`, `False`)
- `type` — first-class type tag returned by `typef(x)`
- `list[T]` — homogeneous mutable list (`list[int]`, `list[str]`, `list[float]`, `list[bool]`, nested `list[list[int]]`)
- `dict[K, V]` — insertion-ordered homogeneous mutable dictionary (`K` in `str | int | bool`, e.g., `dict[str, int]`, `dict[str, list[int]]`)
- `Option[T]` — explicit nullable wrapper accepting `None` or `T` (`Option[int]`, `Option[str]`); `TypeCheckerService` rejects using `Option[T]` as `T` unless narrowed (`if x != None:`, early-exit guard `if x == None: return`, `requires x != None`) or unwrapped via `unwrapf`
- `Result[T, E]` — checked error-handling wrapper (`Ok(val)` / `Err(err)`); inspect with `is_okf(r)` / `is_errf(r)` (with flow-sensitive narrowing in `if`/`else`/early-exit guards/`requires`) and extract via `unwrap_okf(r[, default])` / `unwrap_errf(r)`
- `struct Name:` — top-level typed data record with fields (`field: T`), optional `requires` invariants checked at construction (`Name(...)`), field mutation (`p.field = v`), and methods (`def m(self, ...)`) checked after mutation
- `enum Name:` — top-level algebraic sum type with unit (`Red`) and payload (`Circle(float)`) variants (`Enum.Variant` / `Enum.Variant(args)`) matched exhaustively with `match expr:` / `case Pattern:`

> **Important:** Empty literals `[]` and `{}` require an explicit typed target (`xs: list[int] = []`, `d: dict[str, int] = {}`, or typed return/parameter); untyped `printf([])` or `printf({})` fails static type checking.

### Declarations & Reassignment
Every variable **must** be declared with an explicit type annotation before use:
```mofo
count: int = 0
ratio: float = 5 / 2
items: list[int] = [1, 2, 3]
```
After declaration, variables and list elements can be updated while preserving their static type:
```mofo
count = count + 1
count += 2          # supports +=, -=, *=, /=, //=, %=, **=
items[0] = 99
items[-1] += 10
```

### Operators & Comparisons
- Arithmetic: `+`, `-`, `*`, `/` (always produces `float`), `//` (floor div), `%` (floor mod), `**` (power), unary `+` / `-`
- Comparisons (chained Python-style supported): `==`, `!=`, `<`, `<=`, `>`, `>=`, `in`, `not in`
- Logical (short-circuiting): `and`, `or`, `not`
- Indexing & slicing: `xs[i]` and `s[i]` support negative indices; `xs[start:end[:step]]` and `s[start:end[:step]]` slice `list[T]` and `str`; `str` is immutable (`s[0] = "x"` is a type error).

### Control Flow (Spaces Only — No Tabs)
- `if <cond>:` / `elif <cond>:` / `else:`
- `match <expr>:` / `case <pattern>:` (exhaustive over `enum`, `Option[T]`, `Result[T, E]`, `bool`, or primitives with `case _:`)
- `while <cond>:`
- `for i in rangef(stop):` / `rangef(start, stop[, step]):`
- `for item in items:` (supports `list[T]`, `dict[K, V]` keys, and `str`)
- Loop controls: `break`, `continue`, `pass`
- Comments: `# inline or full-line`

### Modules (`import` / `from ... import ...`)
- Top-level relative module imports are supported: `import utils`, `import lib.math as m`, `from lib.math import add as plus`.
- Module functions/globals are accessed with `m.add(...)` / `m.CONST` or imported directly; circular imports and non-top-level imports fail static checks.
Functions require typed parameters and use `-> <type>` when returning a value (omit `-> ...` for void procedures):
```mofo
def clamp(value: int, low: int, high: int) -> int:
    requires low <= high
    ensures low <= result <= high
    if value < low:
        return low
    if value > high:
        return high
    return value
```
Contract rules:
- `requires <bool_expr>` and `ensures <bool_expr>` must appear at the **top** of the `def` body.
- `ensures` binds `result` (only when `-> return_type` is declared).
- All non-void control-flow paths must definitely `return`.
- `TypeCheckerService` rejects non-`bool` contracts, statically `False` `requires`/`ensures` clauses, `rangef(..., 0)` constant zero step, and out-of-bounds constant `ListLiteral` indices during `mofo check`.
- Runtime assertion statement: `assertf(condition)` or `assertf(condition, "message")` (**parentheses are required**).

### Built-in Functions (`*f` Naming Convention)
| Function | Purpose |
| --- | --- |
| `printf(expr)` | Print value followed by newline (statement) |
| `inputf([prompt]) -> str` | Optional prompt (no newline), reads line from stdin |
| `typef(expr) -> type` | Returns runtime type tag (`<class 'int'>`, etc.) |
| `intf([x]) -> int` | Converts numeric/str/bool to `int` (`0` default) |
| `floatf([x]) -> float` | Converts numeric/str/bool to `float` (`0.0` default) |
| `strf([x]) -> str` | Converts value to `str` (`""` default) |
| `boolf([x]) -> bool` | Converts value using Python truthiness (`False` default) |
| `absf(x)` | Absolute value (`int` or `float`) |
| `powf(base, exp[, mod])` | Exponentiation (3-arg modular exponentiation for ints) |
| `minf(a, ...)` / `maxf(a, ...)` | Minimum / maximum across 2+ args (or a list) |
| `lenf(x) -> int` | Length of `str`, `list[T]`, or `dict[K, V]` |
| `keysf(d) -> list[K]` | Insertion-ordered keys list of `dict[K, V]` |
| `valuesf(d) -> list[V]` | Insertion-ordered values list of `dict[K, V]` |
| `getf(d, key) -> Option[V]` | Safe dict lookup returning `None` if key missing |
| `unwrapf(opt[, default]) -> T` | Unwraps `Option[T]` (or returns `default` when `None`) |
| `appendf(items, val)` | Appends `val` to mutable `list[T]` in place (statement) |
| `popf(items[, idx]) -> T` | Removes and returns item at `idx` (default `-1`) |
| `sortf(items)` | Sorts `list[int \| float \| str \| bool]` in place (statement) |
| `splitf(s[, sep]) -> list[str]` | Splits `str` on whitespace or `sep` |
| `joinf(sep, items) -> str` | Joins `list[str]` elements using `sep` |
| `trimf(s) -> str` | Strips leading and trailing whitespace |
| `formatf(tmpl, ...args) -> str` | Positional `{}` template formatting (`{{`/`}}` for literal braces) |
| `replacef(s, old, new) -> str` | Replaces occurrences of `old` with `new` in `s` |
| `upperf(s) -> str` / `lowerf(s) -> str` | Uppercase / lowercase conversion of `s` |
| `argsf() -> list[str]` | Script CLI arguments (`[script_path, ...args]`; empty in `mofo test`) |
| `envf(name) -> Option[str]` | Looks up environment variable (`None` if unset) |
| `existsf(path) -> bool` | Checks whether `path` exists |
| `readf(path) -> str` | Reads UTF-8 file contents (raises `IoError` on failure) |
| `try_readf(path) -> Result[str, str]` | Non-throwing file read returning `Ok(text)` or `Err(msg)` |
| `try_intf(s) -> Result[int, str]` | Non-throwing integer parse returning `Ok(n)` or `Err(msg)` |
| `Ok(val)` / `Err(err)` | Constructs `Result[T, E]` success or error variants |
| `is_okf(r)` / `is_errf(r) -> bool` | Checks whether `Result[T, E]` is `Ok` or `Err` (narrows branch state) |
| `unwrap_okf(r[, def])` / `unwrap_errf(r)` | Extracts inner `Ok` value or `Err` error (`def` fallback optional for `unwrap_okf`) |
| `writef(path, content)` | Writes UTF-8 `content` to `path` in place (statement) |
| `rangef(stop \| start, stop[, step])` | Integer range iterator in `for ... in rangef(...)` |

### Common Python Pitfalls to Avoid (Unsupported in Mofo)
- Do **NOT** omit `: type` on initial variable declarations (`x = 1` fails to parse).
- Do **NOT** use Python names without `f`: use `printf`, `inputf`, `typef`, `intf`, `floatf`, `strf`, `boolf`, `absf`, `powf`, `minf`, `maxf`, `lenf`, `keysf`, `valuesf`, `getf`, `unwrapf`, `appendf`, `popf`, `sortf`, `splitf`, `joinf`, `trimf`, `formatf`, `replacef`, `upperf`, `lowerf`, `argsf`, `envf`, `existsf`, `readf`, `try_readf`, `try_intf`, `is_okf`, `is_errf`, `unwrap_okf`, `unwrap_errf`, `writef`, `rangef`, and `assertf(...)`.
- Do **NOT** use bare `assert cond` — always write `assertf(cond)` or `assertf(cond, "msg")`.
- Do **NOT** call methods like `items.append(x)` — use `appendf(items, x)`. Method calls are valid on `struct` instances (`p.method(...)`) and imported module namespaces (`mod.fn(...)`).
- Do **NOT** use tabs for indentation — use 4 spaces per block.
- Unsupported syntax: `class`, arbitrary method calls like `items.append(x)` (except `struct` methods/fields and imported module functions `mod.fn()`), sets (`{1, 2}`), `tuple`, list comprehensions, `lambda`, f-strings (`f"{x}"`), `try`/`except`, default parameter values.

---

## 2. Deterministic Agent Verification Workflow (`--json` CLI)

Always verify `.mofo` files with structured JSON output before concluding:

1. **Static lex, parse, type-check, and contract check (no execution):**
   ```bash
   mofo --json check path/to/file.mofo
   ```
   - Pass (`exit 0`): `{"ok":true,"command":"check","file":"..."}`
   - Failure (`exit 1`): `{"ok":false,"command":"check","file":"...","stage":"lex|parse|typecheck|io|cli","error_type":"...","line":12,"column":5,"message":"..."}`

2. **Run isolated unit tests (`def test_*():`):**
   Write zero-parameter void functions named `test_*` using `assertf(...)` and contracts:
   ```mofo
   def test_addition():
       assertf(1 + 1 == 2)
   ```
   Run one file or recursively discover all `.mofo` files in a directory:
   ```bash
   mofo --json test path/to/file_or_dir
   ```
   Each `test_*` executes in its own isolated runtime symbol scope; non-test `.mofo` files are type-checked without being executed.

3. **Execute a program and inspect captured stdout:**
   ```bash
   mofo --json path/to/file.mofo
   ```
   Returns `{"ok":true,"command":"run","file":"...","output":[...]}` on exit `0` or a structured diagnostic (`"stage":"runtime"`, e.g. `PreconditionError`, `PostconditionError`, `AssertionError`, `IndexError`, `ZeroDivisionError`) on exit `1`.

---

## 3. Repository Architecture (For Compiler/Runtime Contributors)

This crate (`Cargo.toml`, zero external dependencies) uses a strict **Hexagonal (Ports & Adapters)** layout:
- `src/shared/` — cross-cutting `DataType`, `MofoError`, `DiagnosticMeta`
- `src/compiler/` — bounded context (`domain/`, `ports/`, `services/`, `helpers/`, `adapters/`) orchestrating `LexerService` -> `ParserService` -> `TypeCheckerService`
- `src/runtime/` — bounded context (`ExecutionService`, value model, I/O & symbol ports/adapters)
- `src/cli/` — composition root (`runner.rs`, `mapper.rs`, `json.rs`, `test_runner.rs`)
- Verify all repository changes with:
  ```bash
  cargo test --locked
  ```
- **Documentation & Examples:** Add any new language syntax/feature examples directly to the relevant chapter inside `docs/` (and register new pages in `docs/SUMMARY.md`) rather than creating an `examples/` directory. Do **not** bump package versions unless explicitly instructed by the user.
