# Differences from Python

Mofo uses Python-like syntax and semantics for indentation, arithmetic, truthiness, and comparisons, while intentionally tightening types and removing dynamic features that defeat static checking.

| Feature | Python | Mofo |
| --- | --- | --- |
| Variable declaration | `x = 10` | `x: int = 10` (explicit `: type` required) |
| Print & input | `print(x)`, `input(p)` | `printf(x)`, `inputf(p)` |
| Type inspection | `type(x)` | `typef(x)` |
| Conversions | `int(x)`, `float(x)`, `str(x)`, `bool(x)` | `intf(x)`, `floatf(x)`, `strf(x)`, `boolf(x)` |
| Math & bounds | `abs`, `pow`, `min`, `max`, `len`, `range` | `absf`, `powf`, `minf`, `maxf`, `lenf`, `rangef` |
| List & string ops | `xs.append`, `pop`, `sort`, `split`, `join`, `strip` | `appendf`, `popf`, `sortf`, `splitf`, `joinf`, `trimf` |
| Membership | `x in xs`, `x not in xs` | `x in xs`, `x not in xs` |
| Optionals | Not built in | `Option[T]`, `None`, `getf`, `unwrapf`, `if x != None:` |
| Modules | `import m`, `from m import f as g` | `import m`, `from m import f as g` (top-level relative `.mofo`) |
| Data records | `class` / `@dataclass` | `struct Name:` with typed fields & `requires` invariants |
| Slicing | `xs[a:b]`, `xs[::-1]` | `xs[a:b]`, `xs[::-1]` |
| Assertions | `assert cond, msg` | `assertf(cond, msg)` (parentheses required) |
| Function contracts | Not built in | `requires <bool>` / `ensures <bool>` |
| Indentation | Spaces or tabs | **Spaces only** (tabs fail lexing) |

## Intentionally Unsupported Python Syntax

The following Python constructs are **not** part of Mofo:
- `class` definitions or methods (use `struct` records + top-level typed `def` functions and `*f` built-ins)
- Sets (`{1, 2}`) and tuples (`(a, b)`)
- List comprehensions (`[x for x in xs]`)
- `lambda` expressions, generators (`yield`), and decorators (`@`)
- f-strings (`f"{x}"`) — use `formatf("{}", x)` or `strf(x)` with `+` instead
- `try` / `except` exception handling
- Default parameter values (`def f(x: int = 1):`)
