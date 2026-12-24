# Typed Lists (`list[T]`)

Mofo provides homogeneous mutable lists parameterized by an element type `list[T]`, including nested lists like `list[list[int]]`.

## Creating Lists

```mofo
nums: list[int] = [10, 20, 30]
words: list[str] = ["a", "b"]
empty_floats: list[float] = []
matrix: list[list[int]] = [[1, 2], [3, 4]]
```

> **Empty Lists:** Because lists are homogeneous, an empty list literal `[]` requires a known target type (`xs: list[int] = []`, a typed `return []`, or a typed parameter). Untyped `printf([])` fails static type checking.

## Indexing, Mutation & Built-ins

- Read elements with `xs[i]` (supports negative indices like `xs[-1]`).
- Slice lists and strings with `xs[start:end]` or `xs[start:end:step]` (all bounds optional, e.g. `xs[::-1]`).
- Mutate elements with `xs[i] = val` or compound assignment `xs[i] += val`.
- Append elements with `appendf(xs, val)`, remove and return with `popf(xs[, idx])`, and sort in place with `sortf(xs)` (statement).
- Check membership with `x in xs` and `x not in xs`.
- Measure length with `lenf(xs) -> int`.
- Concatenate two lists of the same type with `+`.

```mofo
def get_at(items: list[int], idx: int) -> int:
    requires idx >= 0 and idx < lenf(items)
    return items[idx]

nums: list[int] = [30, 10, 20]
appendf(nums, 40)
nums[0] += 5

printf(nums)               # [35, 10, 20, 40]
printf(get_at(nums, 2))    # 20
printf(nums[1:3])          # [10, 20]
printf(nums[::-1])         # [40, 20, 10, 35]
printf(20 in nums)         # True

sortf(nums)
last: int = popf(nums)
printf(nums)               # [10, 20, 35]
printf(last)               # 40
printf(typef(nums))        # <class 'list'>

total: int = 0
for n in nums:
    total += n
printf(total)              # 65
```

## Shared Reference Semantics

Lists are mutable reference values: passing a `list[T]` to a function or binding another variable to it shares the underlying elements.

```mofo
def push_doubled(target: list[int], val: int):
    requires val > 0
    ensures lenf(target) > 0
    appendf(target, val * 2)

xs: list[int] = []
push_doubled(xs, 6)
printf(xs)                 # [12]
```

## Compile-Time vs Runtime Bounds

- **Non-int index** (`xs["0"]`) or **wrong element type** (`appendf(xs, "hi")`, `[1, "two"]`) fails statically in `mofo check`.
- **Constant literal out-of-bounds** (`[10, 20][2]`, `[10, 20][-3]`) fails statically in `mofo check`.
- **Dynamic out-of-bounds** (`xs[99]`) raises `IndexError` at runtime.
- `str` values support read indexing (`s[0]`) and `lenf(s)` but are immutable (`s[0] = "z"` fails static type checking).
