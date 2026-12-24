# The Mofo Programming Language

Mofo is a **statically typed**, **Python-inspired**, **indentation-scoped** programming language implemented in pure Rust with zero external crate dependencies.

It combines Python's clean, readable block syntax with upfront static type checking, built-in `requires`/`ensures` contracts, an isolated unit test runner, and deterministic JSON diagnostics designed for both humans and AI coding agents.

## Why Mofo?

- **Explicit Static Types:** Every variable and function parameter declares its type (`str`, `int`, `float`, `bool`, `type`, `list[T]`), and `mofo check` catches mismatches across every branch before any code runs.
- **Design-by-Contract First:** Functions declare `requires` preconditions and `ensures` postconditions (with `result`), backed by runtime enforcement and compile-time contradiction checks.
- **Zero-Dependency Interpreter & Tooling:** Built as a clean Hexagonal Rust binary featuring an interactive REPL, static type checker (`mofo check`), isolated test runner (`mofo test`), and `--json` mode.
- **Clear Built-in Naming (`*f`):** Built-in functions follow a consistent `*f` naming convention (`printf`, `inputf`, `typef`, `intf`, `lenf`, `assertf`, `rangef`, and friends) so they never collide with user variable names.

## A Quick Taste

```mofo
# Safe integer division with contracts and assertions
def safe_div(a: int, b: int) -> int:
    requires b != 0
    ensures result * b + (a % b) == a
    return a // b

def test_safe_div():
    assertf(safe_div(17, 5) == 3)
    assertf(safe_div(-7, 2) == -4)

printf(safe_div(17, 5))
```

Save as `hello.mofo` and inspect or run it:

```bash
mofo check hello.mofo
mofo test hello.mofo
mofo hello.mofo
```

> **Note:** Every language feature example lives directly inside this documentation (`docs/`). When adding new features to Mofo, add runnable examples in the corresponding chapter here rather than creating standalone files.
