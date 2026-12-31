# Unit Testing (`mofo test`)

Mofo includes a built-in unit test runner inspired by Cargo and pytest, requiring zero external test frameworks.

## Writing Tests

Any top-level function whose name begins with `test_` and takes **zero parameters with no return type** (`def test_*():`) is automatically recognized as a test case. Use `assertf(...)` and contracts inside tests.

```mofo
# tests_example.mofo
def add(a: int, b: int) -> int:
    ensures result == a + b
    return a + b

shared_items: list[int] = [1, 2]

def test_addition():
    assertf(add(2, 3) == 5, "addition should return 5")
    assertf(add(-4, 4) == 0, "opposite integers sum to 0")

def test_isolation_part_one():
    appendf(shared_items, 99)
    assertf(lenf(shared_items) == 3)

def test_isolation_part_two():
    # Runs in a fresh isolated sandbox so test_isolation_part_one mutations do not leak
    assertf(lenf(shared_items) == 2)
```

## Running Tests

Run tests in a single file or recursively discover `.mofo` files across a directory (defaults to `.`), optionally narrowing by a case-sensitive test-name substring with `--filter`:

```bash
mofo test
mofo test path/to/suite_or_file
mofo test path/to/suite_or_file --filter addition
mofo test --filter=isolation path/to/suite_or_file
```

### Discovery & Isolation Rules
1. **Recursive Discovery:** When given a directory, `mofo test` walks subdirectories in deterministic sorted order, skipping hidden directories (`.git`, etc.) as well as `target`, `node_modules`, `dist`, and `build`.
2. **Static Check First:** Every discovered `.mofo` file is lexed, parsed, and type-checked. Compile failures appear under `file_errors` and fail the run.
3. **Filtering:** `--filter <substring>` (or `--filter=<substring>`) selects only `def test_*` functions whose names contain `<substring>`. Skipped tests are counted in `filtered_out`.
4. **Safe Non-Test Skipping:** `.mofo` files that contain no matching `def test_*` functions are compiled and checked, but **never executed** (so interactive scripts calling `inputf()` do not block test runs).
5. **Per-Test Sandbox:** Each `test_*` function executes in a fresh `ExecutionService` with isolated memory symbols and captured output.
6. **Signature Enforcement:** A `test_*` function with parameters or a `-> return_type` fails with `InvalidTestSignature`.
