# Control Flow

Mofo uses Python-style indentation with **spaces only** (tabs are rejected by the lexer with `IndentationError`). Use consistent 4-space blocks beneath `:`.

## Conditionals (`if` / `elif` / `else`)

```mofo
score: int = 85

if score >= 90:
    printf("A")
elif score >= 80:
    printf("B")
else:
    printf("C")
```

Note that `TypeCheckerService` checks variables declared inside conditional branches cleanly with scoped snapshots so local branch variables do not leak across sibling branches.

## Loops (`while`, `for ... in rangef(...)`)

### `while` Loops & Loop Controls (`break`, `continue`, `pass`)

```mofo
n: int = 3
while n > 0:
    printf(n)
    n -= 1
    if n == 1:
        break
```

- `break`: exits the innermost enclosing loop immediately.
- `continue`: jumps to the next iteration of the innermost enclosing loop.
- `pass`: explicit no-op statement for empty blocks.

Using `break` or `continue` outside a loop is rejected statically or at runtime.

### `for` Loops with `rangef`

`rangef` supports 1, 2, or 3 `int` arguments:
- `rangef(stop)`: `0, 1, ..., stop - 1`
- `rangef(start, stop)`: `start, start + 1, ..., stop - 1`
- `rangef(start, stop, step)`: steps by `step` (negative steps count downward)

```mofo
total: int = 0
for i in rangef(1, 6):
    if i == 3:
        continue
    total += i
printf(total)   # 1 + 2 + 4 + 5 = 12
```

> **Static Check:** Providing a constant `0` step (e.g. `rangef(0, 10, 0)`) fails `mofo check` with `"rangef() arg 3 must not be zero."`.

### `for` Iteration over Lists and Strings

You can iterate directly over `list[T]` elements or characters in a `str`:

```mofo
items: list[int] = [10, 20, 30]
for x in items:
    printf(x)

for ch in "hi":
    printf(ch)
```
