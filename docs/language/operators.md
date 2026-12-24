# Operators & Expressions

## Arithmetic Operators

| Operator | Operation | Result Type | Notes |
| --- | --- | --- | --- |
| `+` | Addition / Concatenation | `int`, `float`, `str`, `list[T]` | Also concatenates `str + str` and `list[T] + list[T]` |
| `-` | Subtraction | `int` or `float` | Numeric types only |
| `*` | Multiplication | `int` or `float` | Numeric types only |
| `/` | True division | Always `float` | Matches Python 3 (`4 / 2` is `2.0`) |
| `//` | Floor division | `int` or `float` | Rounds toward negative infinity (`-7 // 2 == -4`) |
| `%` | Floor modulo | `int` or `float` | Sign matches divisor (`-7 % 3 == 2`) |
| `**` | Exponentiation | `int` or `float` | Negative `int` literal exponent produces `float` (`2 ** -2 == 0.25`) |
| `+x`, `-x` | Unary plus / minus | `int` or `float` | Arithmetic negation / identity |

Mixing `int` and `float` promotes the result to `float`.

### Integer & Built-in Math Example

```mofo
a: int = 10
b: int = 3

printf(a + b)                   # 13
printf(a - b)                   # 7
printf(a * b)                   # 30
printf(a // b)                  # 3
printf(a % b)                   # 1
printf(a ** b)                  # 1000
printf(absf(-42))               # 42
printf(powf(2, 8))              # 256
printf(minf(a, b, -5))          # -5
printf(maxf(a, b, -5))          # 10
printf(strf(a) + " + " + strf(b)) # 10 + 3
```

### Float Promotion & True Division Example

```mofo
pi: float = 3.14159
ratio: float = 5 / 2
neg_pow: float = 2 ** -2

printf(pi)                      # 3.14159
printf(ratio)                   # 2.5
printf(typef(4 / 2))            # <class 'float'>
printf(neg_pow)                 # 0.25
printf(floatf("12.5") + 2)      # 14.5
printf(intf(3.9))               # 3
```

## Comparison, Membership & Chained Comparisons

Supported comparison operators: `==`, `!=`, `<`, `<=`, `>`, `>=`, `in`, `not in`.

Just like Python, comparisons can be chained and evaluate operands from left to right with short-circuiting (`1 < 5 <= 5` checks `1 < 5` and `5 <= 5` without evaluating middle operands twice):

```mofo
in_range: bool = 1 < 5 <= 5
has_sub: bool = "fo" in "mofo" and "xyz" not in "mofo"
nums: list[int] = [10, 20, 30]
has_num: bool = 20 in nums and 99 not in nums

printf(in_range)                # True
printf(has_sub)                 # True
printf(has_num)                 # True
```

- Equality (`==`, `!=`) works across values.
- Ordering (`<`, `<=`, `>`, `>=`) requires compatible numeric, `str`, or `bool` types.
- Membership (`in`, `not in`) checks substring containment on `str` or element equality on `list[T]`.

## Logical Operators (`and`, `or`, `not`)

- `not x` returns a `bool` (`True` if `x` is falsy, `False` otherwise).
- `a and b` and `a or b` **short-circuit** and return the deciding operand value (matching Python semantics):
  - `False and (1 / 0 == 0)` safely evaluates to `False` without raising `ZeroDivisionError`.
  - `"" or "fallback"` evaluates to `"fallback"`.

```mofo
flag: bool = True
logic: bool = not False and (10 > 3 or 2 == 5)

printf(flag)                    # True
printf(typef(flag))             # <class 'bool'>
printf(logic)                   # True
printf(boolf(0))                # False
printf(boolf("mofo"))           # True
```

### Truthiness Rules (`boolf`)

Falsy values: `False`, `0`, `0.0`, `""`, and empty list `[]`. All other values are truthy.
