# Multi-File Modules (`import`)

Mofo programs and test suites can be organized across multiple `.mofo` files using top-level `import` and `from ... import ...` statements.

## Syntax

Modules are resolved relative to the importing file's directory (dots map to subdirectories, e.g. `lib.math` resolves to `lib/math.mofo`):

- `import math_utils` — binds `math_utils` so functions/globals are accessed as `math_utils.add(2, 3)` and `math_utils.PI`.
- `import lib.math_utils as m` — binds the module under local alias `m`.
- `from math_utils import safe_div, PI` — imports symbols directly into the module's scope.
- `from math_utils import safe_div as div` — imports with a local alias.

## Multi-File Project Example

`lib/calc.mofo`:

```text
SCALE: int = 10

def helper(x: int) -> int:
    return x * SCALE

def scaled_add(a: int, b: int) -> int:
    requires a >= 0 and b >= 0
    return helper(a + b)
```

`main.mofo`:

```text
import lib.calc as calc
from lib.calc import scaled_add

printf(calc.SCALE)
printf(calc.scaled_add(2, 3))
printf(scaled_add(4, 5))
```

Run or test cleanly across files:

```bash
mofo check main.mofo
mofo test .
mofo main.mofo
```

## Module Rules & Guarantees

1. **Top-Level Only:** `import` and `from ... import ...` must appear at module top level (imports inside `def`/`if`/`while`/`for` are rejected statically).
2. **Cycle Detection:** Circular imports (`a.mofo -> b.mofo -> a.mofo`) are rejected during compilation.
3. **Diamond Deduplication:** When multiple files import the same shared dependency, its top-level initialization executes **once**.
4. **Symbol Isolation & Static Checking:** Private helper functions or globals in an imported module never collide with same-named symbols in the caller, and all cross-module calls, contracts, and member accesses are statically type-checked.
5. **Isolated `mofo test`:** Running `mofo test` discovers `def test_*():` functions in each test file without re-running imported module tests.
