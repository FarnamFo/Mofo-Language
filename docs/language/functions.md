# Functions & Recursion

Functions in Mofo are statically typed, support forward and mutual recursion, and enforce return-path exhaustiveness at compile time.

## Defining Functions

- **Value-returning functions** specify `-> return_type`.
- **Void procedures** omit `-> ...` and cannot return a value (`return <expr>` inside a void procedure is a type error; bare `return` is permitted).
- Every parameter requires an explicit `: type` annotation.

```mofo
def add(a: int, b: int) -> int:
    return a + b

def greet(name: str):
    printf("Hello, " + name + "!")

def fib(n: int) -> int:
    if n <= 1:
        return n
    return fib(n - 1) + fib(n - 2)

greet("Mofo")       # Hello, Mofo!
printf(add(10, 25)) # 35
printf(fib(7))      # 13
```

## Scoping Rules

- Parameters are bound in the function's local call frame.
- Variable declarations inside a function remain local to that call frame.
- Functions can read and update previously declared global variables; local declarations with the same name as a global shadow it only inside that function scope.
- `list[T]` values are passed by shared reference (see [Typed Lists](lists.md)).

## Static Safety Checks on Functions

During `mofo check` (before execution), `TypeCheckerService` verifies:
1. **All uncalled functions** are type-checked.
2. **Forward calls** work because top-level `def` signatures are pre-registered across the file.
3. **Return-path exhaustiveness:** Every control-flow path in a function with `-> return_type` must definitely `return` a value of that exact type (`if ... elif ... else` must return on every branch including `else`).
4. **Recursion depth limit:** Runtime guards infinite recursion (`RecursionLimitExceeded`, max depth `64`).
