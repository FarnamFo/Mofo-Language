---
name: mofo-language
description: Write, static-check, contract-verify, and test Mofo Language (.mofo) programs reliably using mofo check --json and mofo test --json.
---

# Mofo Language Skill

Use this skill whenever creating, editing, debugging, or testing `.mofo` source files.

## Quick Rules (Avoid Hallucinated Python)
1. **Explicit types on declarations:** `name: type = value` (`str`, `int`, `float`, `bool`, `type`, `list[T]`, `dict[K, V]`, `Option[T]`, `Result[T, E]`, `struct`, or `enum` types). Use `Option[T]` + `if x != None:` or `unwrapf(...)`, `Result[T, E]` (`Ok`/`Err`, `is_okf`/`is_errf`, `unwrap_okf`/`unwrap_errf`, `try_readf`, `try_intf`), and exhaustive `match expr:` / `case pattern:` blocks for `enum` / `Option` / `Result`.
2. **`*f` built-in names:** `printf(x)`, `inputf([p])`, `typef(x)`, `intf(x)`, `floatf(x)`, `strf(x)`, `boolf(x)`, `absf(x)`, `powf(b, e[, m])`, `minf(...)`, `maxf(...)`, `lenf(x)`, `keysf(d)`, `valuesf(d)`, `getf(d, k)`, `unwrapf(opt[, def])`, `appendf(xs, v)`, `popf(xs[, i])`, `sortf(xs)`, `splitf(s[, sep])`, `joinf(sep, xs)`, `trimf(s)`, `formatf(tmpl, ...)`, `replacef(s, old, new)`, `upperf(s)`, `lowerf(s)`, `argsf()`, `envf(name)`, `existsf(path)`, `readf(path)`, `try_readf(path)`, `try_intf(s)`, `is_okf(r)`, `is_errf(r)`, `unwrap_okf(r[, def])`, `unwrap_errf(r)`, `writef(path, content)`, `rangef(...)`, and `assertf(cond[, msg])`.
3. **4-space indentation only:** Tabs trigger `IndentationError`.
4. **Contracts at top of `def`:** Place `requires <bool>` and `ensures <bool>` (referencing `result` when `-> return_type` is set) immediately below `def ...:`.
5. **Isolated tests:** Put unit tests in 0-parameter void functions named `def test_*():` using `assertf(...)`.

## Verification Loop
Run both static check and tests in JSON mode on every edit:

```bash
mofo --json check path/to/file.mofo
mofo --json test path/to/file_or_dir
mofo --json path/to/file.mofo
```

- If `"ok": false`, read `"stage"`, `"error_type"`, `"line"`, `"column"`, and `"message"`, fix the exact line/type/contract issue, and re-run.
- Never assume Python standard library modules (`import sys`), classes, sets/tuples, comprehensions, lambdas, or f-strings exist; Mofo `import` resolves relative `.mofo` files only, keeping the core grammar small, typed, and contract-checked.
