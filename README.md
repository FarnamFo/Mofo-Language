<p align="center">
  <img src="assets/logo.png" alt="Mofo Language Logo" width="180" />
</p>

# Mofo Language

Mofo Language is a static-typed, interpreted programming language inspired by Python. It offers Python-like syntax with built-in support for `printf` and static typing. Variables must be declared with their type during assignment.

## Features
- **Static Typing**: Variables are declared with a type (e.g., `name: str = "value"`).
- **Python-like Syntax**: Easy to read and write.
- **Built-in `printf`, `inputf`, & `typef` Functions**: Print output, read user input, and inspect runtime types (`<class 'str'>`, `<class 'int'>`, `<class 'float'>`, `<class 'bool'>`, `<class 'type'>`).
- **Variable Declaration and Usage**: Supports `str`, `int`, `float`, `bool`, `type`, and `list[T]` static types.

## Installation

### macOS & Linux (Install Script)
```bash
curl -fsSL https://raw.githubusercontent.com/FarnamFo/Mofo-Language/main/scripts/install.sh | sh
```
Optionally pin a version or custom directory:
```bash
MOFO_VERSION=0.6.0 MOFO_INSTALL_DIR="$HOME/.local/bin" \
  curl -fsSL https://raw.githubusercontent.com/FarnamFo/Mofo-Language/main/scripts/install.sh | sh
```

### macOS & Linux (Homebrew)
Once a GitHub release is published and `Formula/mofo.rb` is updated with its SHA256 checksums:
```bash
brew tap FarnamFo/mofo https://github.com/FarnamFo/Mofo-Language
brew install FarnamFo/mofo/mofo
```

### Debian / Ubuntu (`.deb`)
Download `mofo_<version>_amd64.deb` from [Releases](https://github.com/FarnamFo/Mofo-Language/releases) and install:
```bash
sudo dpkg -i mofo_0.6.0_amd64.deb
```

### Windows (Installer or `.zip`)
1. Download `mofo-<version>-windows-x86_64-setup.exe` (or the `.zip` archive) from [Releases](https://github.com/FarnamFo/Mofo-Language/releases).
2. Run the installer and follow the instructions.
3. Add `C:\Program Files\MofoLanguage` to your `PATH` if needed, then verify:
   ```powershell
   mofo --version
   ```

### From Source (All Platforms via Cargo)
1. Clone the repository:
   ```bash
   git clone https://github.com/FarnamFo/Mofo-Language.git
   cd Mofo-Language
   ```
2. Build and install:
   ```bash
   cargo install --path .
   ```
3. Verify installation:
   ```bash
   mofo --version
   ```
   Expected output:
   ```plaintext
   Mofo Language 0.6.0
   ```

### VS Code Extension (Syntax Highlighting & File Icon)
1. Download `mofo-language-0.6.0.vsix` from [Releases](https://github.com/FarnamFo/Mofo-Language/releases) (or package [editors/vscode](editors/vscode) with `npx @vscode/vsce package`).
2. Install in VS Code:
   ```bash
   code --install-extension mofo-language-0.6.0.vsix
   ```
3. To display the Mofo logo next to `.mofo` files in the Explorer sidebar, select **Mofo File Icons** under **Preferences: File Icon Theme** (or map `*.mofo` in your active icon theme).

## Documentation

Complete language documentation—covering static types, operators, control flow, functions, typed lists, `requires`/`ensures` contracts, built-ins, `mofo test`, `--json` diagnostics, and compiler architecture—lives in [`docs/`](docs/SUMMARY.md) as an **mdBook** manual:

- Browse the full book directly in [`docs/SUMMARY.md`](docs/SUMMARY.md).
- For LLMs and AI agents (ultra-compact, minimal-token specification): [`llms.txt`](llms.txt) / [`docs/ai/llms.md`](docs/ai/llms.md).
- Build and preview locally with [mdBook](https://rust-lang.github.io/mdBook/):
  ```bash
  mdbook serve --open
  ```
- Generate Rust compiler/runtime API docs with `rustdoc`:
  ```bash
  cargo doc --no-deps --open
  ```

> **Examples Policy:** All language examples live inside the [`docs/`](docs/SUMMARY.md) chapters instead of a separate `examples/` directory.

## Usage

### Running a `.mofo` File
1. Create a `.mofo` file:
   ```mofo
   name: str = "John"
   printf(name)
   ```
2. Run the file:
   ```bash
   mofo your_file.mofo
   ```
   Output:
   ```plaintext
   John
   Execution completed.
   ```

### Interactive REPL
Run `mofo` with no arguments to launch the interactive REPL:
```bash
mofo
```
Supports multi-line blocks (`if`, `while`, `for`, `def`), bare expression evaluation (`2 + 3`), and `exit` / `quit`.

### CLI Options
- `mofo check <file.mofo>`: Lexes, parses, and statically type-checks a `.mofo` file without executing it.
- `mofo test [path]`: Discovers `.mofo` files under `path` (default `.`) and runs every `def test_*():` function in an isolated sandbox.
- `mofo --json <command>`: Emits machine-readable single-line JSON output (supported for `check`, `<file.mofo>`, `test`, and `--version`) with `ok`, `stage`, `error_type`, `line`, `column`, and `message`.
- `--version`, `-V`: Displays the version of the Mofo language.
- `--help`, `-h`: Displays usage and CLI options.

### Syntax
- **Comments (`#`)**:
  ```mofo
  # This is a comment
  x: int = 10 # Inline comment
  ```
- **Variable Declaration**:
  ```mofo
  variable_name: type = value
  ```
  Example:
  ```mofo
  greeting: str = "Hello, World!"
  age: int = 25
  offset: int = -5
  ```
- **Reassignment & Compound Assignment**:
  Once declared with `: type`, variables can be reassigned with `=` or updated with `+=`, `-=`, `*=`, `/=`, `//=`, `%=`, `**=` while preserving their declared static type.
  ```mofo
  count: int = 10
  count = count + 5
  count *= 2
  ```
- **Input (`inputf`)**:
  Works like Python's `input([prompt])`: writes an optional prompt without a newline, reads one line from standard input, and strips the trailing newline.
  ```mofo
  name: str = inputf("Enter your name: ")
  printf(name)
  ```
- **Type Inspection (`typef`)**:
  Works like Python's `type(object)`: returns the type of an expression (`<class 'str'>`, `<class 'int'>`, `<class 'type'>`).
  ```mofo
  age: int = 25
  t: type = typef(age)
  printf(t)
  printf(typef(t))
  ```
  Output:
  ```plaintext
  <class 'int'>
  <class 'type'>
  ```
- **Numeric Operations & Built-in Math/Conversion Functions**:
  - **Operators**: `+`, `-`, `*`, `/` (true float division), `//` (floor division), `%` (floor modulo), `**` (power), unary `+`/`-`, and `()` grouping, with `int` + `float` promotion.
  - **Functions**: `intf([x])`, `floatf([x])`, `strf([x])`, `absf(x)`, `powf(base, exp[, mod])`, `minf(a, ...)`, `maxf(a, ...)`.
  ```mofo
  sum: int = (10 + 5) * 2
  half: float = 5 / 2
  power: int = powf(2, 8)
  parsed: float = floatf("3.14")
  printf(absf(-sum))
  ```
- **Booleans, Comparisons & Logic (`bool`, `boolf`)**:
  - Literals: `True`, `False`
  - Comparisons (supports Python-style chaining): `==`, `!=`, `<`, `<=`, `>`, `>=`
  - Logical operators (short-circuiting): `and`, `or`, `not`, plus `boolf([x])`
  ```mofo
  is_adult: bool = 18 <= 25 < 65
  allowed: bool = is_adult and not False
  printf(allowed)
  ```
- **Control Flow (`if` / `elif` / `else`, `while`, `for` / `rangef`)**:
  Uses Python-style space indentation and supports `break`, `continue`, and `pass`.
  ```mofo
  if age >= 18:
      printf("Adult")
  elif age >= 13:
      printf("Teen")
  else:
      printf("Child")

  for i in rangef(1, 4):
      printf(i)
  ```
- **Functions (`def` / `return`)**:
  Supports typed parameters, optional `-> return_type`, void procedures, local scopes, and recursion.
  ```mofo
  def add(a: int, b: int) -> int:
      return a + b

  def greet(name: str):
      printf("Hello, " + name)

  greet("Mofo")
  printf(add(2, 3))
  ```
- **Contracts & Assertions (`requires`, `ensures`, `assertf`)**:
  Functions can declare preconditions (`requires`) and postconditions (`ensures`, with `result` bound to the return value), alongside runtime `assertf(cond[, message])` checks.
  ```mofo
  def safe_div(a: int, b: int) -> int:
      requires b != 0
      ensures result * b + (a % b) == a
      return a // b

  assertf(safe_div(17, 5) == 3, "division check")
  ```
- **Typed Lists (`list[T]`, `lenf`, `appendf`)**:
  Supports homogeneous typed lists, indexing (including negative indices), element reassignment, `for item in items:`, `lenf(x)`, and `appendf(items, value)`.
  ```mofo
  nums: list[int] = [10, 20, 30]
  appendf(nums, 40)
  nums[0] += 5
  printf(lenf(nums))
  printf(nums[-1])
  ```
- **Printing (`printf`)**:
  ```mofo
  printf(expression)
  ```
  Example:
  ```mofo
  printf(greeting)
  ```

## Contributing
We welcome contributions! To get started:
1. Fork the repository and clone it locally.
2. Make your changes and add tests in the `tests/` directory.
3. Run the tests:
   ```bash
   cargo test
   ```
4. Submit a pull request with a clear description of your changes.

## License
This project is licensed under the [MIT License](LICENSE).

## Contact
For any questions or feedback, feel free to open an issue or contact the maintainer.
