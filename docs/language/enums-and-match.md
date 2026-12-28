# Enum Sum Types & Exhaustive `match`

`enum` defines algebraic sum types whose variants can carry unit tags or typed positional payloads, paired with compile-time exhaustive `match` / `case` pattern matching.

## Defining & Constructing Enums

```mofo
enum Color:
    Red
    Green
    Blue

enum Shape:
    Unit
    Circle(float)
    Rect(float, float)

c: Color = Color.Green
s: Shape = Shape.Rect(3.0, 4.0)

printf(c)              # Color.Green
printf(s)              # Shape.Rect(3.0, 4.0)
printf(c == Color.Red) # False
```

## Exhaustive `match` Statements

`match <expr>:` checks `case` arms in order and requires compile-time exhaustiveness across all variants of an `enum`, `Option[T]` (`Some(v)` / `None`), `Result[T, E]` (`Ok(v)` / `Err(e)`), `bool` (`True` / `False`), or primitives with a wildcard `case _:`:

```mofo
enum Expr:
    Num(int)
    Add(int, int)
    Zero

def eval_expr(e: Expr) -> int:
    match e:
        case Expr.Num(n):
            return n
        case Expr.Add(a, b):
            return a + b
        case Expr.Zero:
            return 0

def describe_opt(opt: Option[int]) -> str:
    match opt:
        case Some(v):
            return formatf("val={}", v)
        case None:
            return "empty"

def parse_or_zero(raw: str) -> int:
    res: Result[int, str] = try_intf(raw)
    match res:
        case Ok(v):
            return v
        case Err(_):
            return 0

printf(eval_expr(Expr.Add(4, 5)))  # 9
printf(describe_opt(42))           # val=42
printf(parse_or_zero("bad"))       # 0
```

- Use `_` as a wildcard catch-all (`case _:`) or to ignore individual bindings (`case Shape.Rect(w, _):`).
- Missing variants, duplicate/unreachable arms, mismatched pattern types, and non-returning `match` arms fail statically in `mofo check`.
