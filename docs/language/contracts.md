# Design-by-Contract & Assertions

Mofo supports first-class **design-by-contract** (`requires` and `ensures` clauses on functions) and runtime assertions (`assertf(...)`), verified both statically and dynamically.

## Function Contracts (`requires` / `ensures`)

Place `requires <bool_expr>` and `ensures <bool_expr>` clauses immediately at the top of a `def` body before executable statements:

```mofo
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

q: int = safe_div(17, 5)
c: int = clamp(42, 0, 10)
assertf(q == 3, "expected 17 // 5 == 3")
assertf(c == 10)
printf(q)   # 3
printf(c)   # 10
```

### Contract Rules
- `requires` preconditions are checked upon **function entry** after binding parameters. A violation raises `PreconditionError`.
- `ensures` postconditions are checked on **every `return`** before leaving the function. A violation raises `PostconditionError`.
- In `ensures` for a function declaring `-> return_type`, the special identifier `result` is bound to the returned value with that return type. `result` is not available inside the function body or on void functions.
- Multiple `requires` and `ensures` clauses may be stacked and are evaluated in declaration order (indexed `#1`, `#2`, ... in runtime errors).
- Void functions can also declare `requires` and `ensures` (for example, checking invariants on mutated global variables or reference `list[T]` parameters).

## Compile-Time Contract Checks

During `mofo check` (before execution), `TypeCheckerService` enforces:
1. Every `requires` and `ensures` expression must statically evaluate to `bool` (non-`bool` expressions are rejected with `TypeError`).
2. `requires` / `ensures` clauses must appear only at the top of a `def` body followed by at least one body statement.
3. Constant expressions in `requires` or `ensures` that statically evaluate to `False` (such as `requires False`, `requires 2 + 2 == 5`, or `ensures not True`) are rejected at compile time because the contract can never succeed.

## Runtime Assertions (`assertf`)

`assertf` accepts a `bool` condition and an optional message string (`str`):

```mofo
assertf(1 + 1 == 2)
assertf(6 // 2 == 3, "division invariant failed")
```

> **Important:** Parentheses are required around `assertf(...)`. Bare `assert cond` is not supported.

If the condition evaluates to `False` at runtime, `ExecutionService` raises `AssertionError`:
- Without message: `Execution Error: AssertionError: assertion failed`
- With message: `Execution Error: AssertionError: <message>`
