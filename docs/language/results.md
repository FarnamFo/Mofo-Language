# Checked Errors (`Result[T, E]`)

Mofo provides checked `Result[T, E]` values so programs can recover cleanly from parsing, validation, or file-reading failures without crashing at runtime.

## Declaring & Constructing `Result[T, E]`

- `Ok(val)` constructs a success value matching `Result[T, E]` when `val: T`.
- `Err(err)` constructs an error value matching `Result[T, E]` when `err: E`.

```mofo
def divide_checked(a: int, b: int) -> Result[int, str]:
    if b == 0:
        return Err("division by zero")
    return Ok(a // b)

good: Result[int, str] = divide_checked(20, 4)
bad: Result[int, str] = divide_checked(20, 0)

printf(good)   # Ok(5)
printf(bad)    # Err('division by zero')
```

## Inspecting, Unwrapping & Flow-Sensitive Narrowing

- `is_okf(r) -> bool` returns `True` when `r` holds `Ok(...)`.
- `is_errf(r) -> bool` returns `True` when `r` holds `Err(...)`.
- `unwrap_okf(r[, default]) -> T` returns the inner `Ok` value (or `default` on `Err`, or raises `ValueError` if called without `default` on `Err`).
- `unwrap_errf(r) -> E` returns the inner `Err` value (or raises `ValueError` on `Ok`).

`TypeCheckerService` tracks `is_okf(r)` / `is_errf(r)` checks (including `not is_okf(r)`, `else:` branches, early-exiting guards `if is_errf(r): return ...`, and `requires is_okf(r)`) and statically rejects contradictory unwraps:

```mofo
def parse_positive(raw: str) -> Result[int, str]:
    parsed: Result[int, str] = try_intf(raw)
    if is_errf(parsed):
        return Err(formatf("bad number: {}", unwrap_errf(parsed)))
    n: int = unwrap_okf(parsed)
    if n <= 0:
        return Err("must be positive")
    return Ok(n)

res: Result[int, str] = parse_positive("42")
if is_okf(res):
    printf(unwrap_okf(res) * 2)   # 84
else:
    printf(unwrap_errf(res))
```

## Non-Throwing Built-ins (`try_intf` & `try_readf`)

- `try_intf(s: str) -> Result[int, str]`: parses an integer string, returning `Err(...)` instead of raising `ValueError` on invalid input.
- `try_readf(path: str) -> Result[str, str]`: reads a UTF-8 file via the configured filesystem port, returning `Err(...)` instead of raising `IoError` when missing or unreadable.

```mofo
missing: Result[str, str] = try_readf("does_not_exist_demo.txt")
printf(is_errf(missing))                    # True
printf(unwrap_okf(missing, "fallback text")) # fallback text
```
