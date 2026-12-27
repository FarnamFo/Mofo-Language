# Typed Struct Records (`struct`)

`struct` declares named composite data types with statically typed fields and optional `requires` invariants enforced at construction and on every field mutation.

## Defining & Constructing Structs

```mofo
struct Point:
    x: float
    y: float
    requires x >= 0.0 and y >= 0.0

struct Rect:
    origin: Point
    width: float
    requires width > 0.0

origin: Point = Point(1.0, 2.0)
box: Rect = Rect(origin, 10.0)
box.origin.x += 4.0

printf(origin)          # Point(x=5.0, y=2.0)
printf(box.origin.x)    # 5.0
printf(typef(origin))   # <class 'Point'>
```

## Struct Methods (`self`) & Contracts

Structs can define methods inside the `struct Name:` block using `def method(self, ...):`. The first parameter is always `self` (implicitly typed as the enclosing struct) and supports `requires` / `ensures` contracts alongside the struct's own invariants:

```mofo
struct Counter:
    value: int
    step: int
    requires value >= 0 and step > 0

    def add(self, times: int) -> int:
        requires times > 0
        ensures result >= self.value
        self.value += self.step * times
        return self.value

    def reset(self):
        self.value = 0

c: Counter = Counter(10, 5)
printf(c.add(3))   # 25
c.reset()
printf(c.value)    # 0
```

## Working with Collections & `Option[Struct]`

Struct types work seamlessly inside `list[T]`, `dict[K, V]` values, `Option[T]`, function signatures, and cross-file `import` statements:

```mofo
struct Item:
    name: str
    qty: int
    requires qty >= 0

def total_qty(items: list[Item]) -> int:
    total: int = 0
    for item in items:
        total += item.qty
    return total

inv: list[Item] = [Item("apple", 3), Item("pear", 2)]
inv[0].qty += 5
printf(total_qty(inv))  # 10
```

## Safety & Invariant Guarantees

- **Compile-time checks:** Field names, field types, constructor arity, unknown struct names, and statically `False` `requires` invariants fail in `mofo check`.
- **Runtime invariant enforcement:** Violating a `requires` clause when calling `Point(...)`, mutating `p.x = -1.0`, or mutating fields inside a method raises `PreconditionError`.
- **Shared mutable references:** Struct instances behave as mutable references when passed to functions or nested inside collections.
