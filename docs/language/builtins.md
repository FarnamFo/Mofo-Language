# Built-in Functions Reference

Mofo built-ins follow a `*f` naming convention so standard words like `type`, `int`, `str`, `len`, `min`, `max`, `input`, and `range` remain free for user variables if needed.

## I/O & Inspection

### `printf(expr)` *(statement)*
Prints any value followed by a newline. Note: `printf` is a statement, not a value-returning expression.

```mofo
printf("Hello, World!")
```

### `inputf([prompt]) -> str`
Writes an optional prompt without a trailing newline, reads one line from standard input, and strips the trailing `\n` or `\r\n`. Raises `InputFailure` on EOF.

```mofo
name: str = inputf("Enter your name: ")
printf(name)
```

### `typef(expr) -> type`
Returns the runtime `type` tag of an expression (`<class 'str'>`, `<class 'int'>`, `<class 'float'>`, `<class 'bool'>`, `<class 'type'>`, `<class 'list'>`).

```mofo
printf(typef(42))          # <class 'int'>
printf(typef(typef(42)))   # <class 'type'>
```

---

## Type Conversions

### `intf([x]) -> int`
Converts `int`, `float` (truncating toward zero), `bool` (`True` → `1`, `False` → `0`), or base-10 numeric `str` to `int`. With no arguments, returns `0`. Raises `ValueError` on invalid strings.

### `floatf([x]) -> float`
Converts `float`, `int`, `bool`, or numeric `str` (including `"inf"`, `"-inf"`, `"nan"`) to `float`. With no arguments, returns `0.0`.

### `strf([x]) -> str`
Converts any value to its `str` representation (`""` with no arguments).

### `boolf([x]) -> bool`
Converts any value using Python truthiness (`False` for `False`, `0`, `0.0`, `""`, `[]`; `True` otherwise). Returns `False` with no arguments.

---

## Math Functions

### `absf(x)`
Returns the absolute value of `x` (`int` → `int`, `float` → `float`).

### `powf(base, exp[, mod])`
- With 2 arguments: raises `base` to `exp` (`int` with non-negative `int` exp returns `int`; negative `int` exp or any `float` operand returns `float`).
- With 3 integer arguments (`powf(base, exp, mod)`): computes modular exponentiation `(base ** exp) % mod` (requires `exp >= 0` and `mod != 0`).

### `minf(a, b, ...)` / `minf(list)`
Returns the smallest element across 2+ comparable arguments or a non-empty `list[T]`.

### `maxf(a, b, ...)` / `maxf(list)`
Returns the largest element across 2+ comparable arguments or a non-empty `list[T]`.

---

## Collections, Ranges & Contracts

### `lenf(x) -> int`
Returns the number of Unicode characters in a `str`, elements in a `list[T]`, or entries in a `dict[K, V]`.

### `keysf(d) -> list[K]`
Returns a `list[K]` of all keys in `d: dict[K, V]` in insertion order.

### `valuesf(d) -> list[V]`
Returns a `list[V]` of all values in `d: dict[K, V]` in insertion order.

### `getf(d, key) -> Option[V]`
Non-throwing dictionary lookup: returns the value for `key` if present in `d: dict[K, V]`, or `None` if missing.

### `unwrapf(opt[, default]) -> T`
Returns the inner value from `opt: Option[T]`. If `opt` is `None`, returns `default` when provided or raises `ValueError` otherwise.

### `appendf(items, val)` *(statement)*
Appends `val` to the end of `items: list[T]` in place. `val` must match element type `T`.

### `popf(items[, idx]) -> T`
Removes and returns the element at `idx` (defaults to `-1`, the last element) from `items: list[T]`. Raises `IndexError` on an empty list or out-of-range index.

### `sortf(items)` *(statement)*
Sorts `items: list[T]` in ascending order in place (`T` must be `int`, `float`, `str`, or `bool`).

### `splitf(s[, sep]) -> list[str]`
Splits `s: str` on arbitrary whitespace when `sep` is omitted, or by exact `sep: str` when provided (raising `ValueError` if `sep == ""`).

### `joinf(sep, items) -> str`
Joins `items: list[str]` into a single `str` separated by `sep: str`.

### `trimf(s) -> str`
Returns `s: str` with leading and trailing whitespace removed.

### `formatf(template, ...) -> str`
Formats `template: str` by replacing `{}` placeholders left-to-right with arguments (use `{{` and `}}` for literal braces). Literal template placeholder counts are verified at compile time.

### `replacef(s, old, new) -> str`
Returns a copy of `s: str` with all occurrences of `old: str` replaced by `new: str`.

### `upperf(s) -> str` / `lowerf(s) -> str`
Returns an uppercase or lowercase copy of `s: str`.

```mofo
raw: str = "  alpha, beta ,gamma  "
cleaned: str = trimf(raw)
parts: list[str] = splitf(cleaned, ",")
sortf(parts)
joined: str = joinf("|", parts)
msg: str = formatf("Items: {}\nUpper: {}", replacef(joined, "|", ", "), upperf(lowerf("Mofo")))
printf(msg)
```

### `rangef(stop)` / `rangef(start, stop[, step])`
Integer range iterator used in `for var in rangef(...):`. `step` defaults to `1` and must not be `0`.

### `assertf(condition[, message])` *(statement)*
Asserts that `condition` (`bool`) evaluates to `True`, raising `AssertionError` otherwise.

## Environment, Arguments & File I/O

Mofo exposes CLI arguments, environment variables, and file I/O through injected runtime ports (OS-backed when running scripts via `mofo`, and sandboxed in-memory during `mofo test`).

### `argsf() -> list[str]`
Returns the script CLI arguments (`[script_path, ...args]`, following Python `sys.argv`; empty in REPL and `mofo test`). Use `argsf()[1:]` to slice trailing flags/values.

### `envf(name) -> Option[str]`
Looks up environment variable `name: str`. Returns `None` if unset; narrow with `if val != None:` or `unwrapf(val, "default")`.

### `existsf(path) -> bool`
Returns `True` if a path exists on the configured filesystem port, `False` otherwise.

### `readf(path) -> str`
Reads UTF-8 text from `path: str`. Raises `IoError` if the file cannot be read.

### `try_readf(path) -> Result[str, str]`
Non-throwing file read returning `Ok(contents)` on success or `Err(message)` on I/O failure.

### `try_intf(s) -> Result[int, str]`
Non-throwing integer parse returning `Ok(n)` on success or `Err(message)` on invalid integer input.

### `Ok(val)` / `Err(err)`
Constructs `Result[T, E]` values (`Ok` for success `T`, `Err` for error `E`).

### `is_okf(r) -> bool` / `is_errf(r) -> bool`
Tests whether `r: Result[T, E]` is `Ok(...)` or `Err(...)`. Also narrows `r` flow-sensitively in `if`/`else`/guards/contracts.

### `unwrap_okf(r[, default]) -> T` / `unwrap_errf(r) -> E`
Extracts the `Ok` or `Err` payload from `Result[T, E]`. `unwrap_okf` accepts an optional fallback `default: T` when `Err`; otherwise contradictory/wrong-variant unwraps raise `ValueError` (and statically proven contradictions fail `mofo check`).

### `writef(path, content)` *(statement)*
Writes `content: str` to `path: str`, creating or overwriting the file. Raises `IoError` if writing fails.

```mofo
args: list[str] = argsf()
mode: str = unwrapf(envf("MOFO_MODE"), "default")
config_path: str = "mofo_config.txt"

def load_or_default(path: str) -> str:
    if existsf(path):
        return readf(path)
    return "empty"

printf(formatf("args={}, mode={}, cfg={}", lenf(args), mode, load_or_default(config_path)))
```
