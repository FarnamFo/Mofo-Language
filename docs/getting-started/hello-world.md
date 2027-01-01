# Hello, Mofo & Interactive REPL

## Your First Program

Create a file ending in `.mofo` (all Mofo source files must use the `.mofo` extension):

```mofo
# hello.mofo
printf("Hello, World!")
```

Run it from your terminal:

```bash
mofo hello.mofo
```

Output:

```text
Hello, World!
Execution completed.
```

You can also validate types and contracts without running the file:

```bash
mofo check hello.mofo
```

Output:

```text
Check passed.
```

## Interactive REPL

Launch the REPL by running `mofo` with no file arguments:

```bash
mofo
```

```text
Mofo Language 0.6.0 (REPL)
Type 'exit' or 'quit' (or press Ctrl+D) to exit.
>>> name: str = "Mofo"
>>> printf("Hello, " + name + "!")
Hello, Mofo!
>>> 2 + 3 * 4
14
>>> def square(n: int) -> int:
...     return n * n
...
>>> square(6)
36
>>> quit
```

### REPL Features
- **Persistent State & Static Checking:** Declared variables, functions, `struct` types (with invariants and methods), and `enum` sum types persist across prompts and are statically type-checked (including `Option`/`Result` flow narrowing and `match` exhaustiveness) with atomic rollback on compile or runtime errors. Types and functions can be redefined interactively.
- **Bare Expressions:** Entering an expression such as `2 + 3`, `square(6)`, or `Shape.Circle(2.0)` evaluates and prints its result directly without requiring `printf(...)`.
- **Multi-Line Blocks & Delimiters:** Lines ending with `:` at top-level delimiter depth (`struct`, `enum`, `def`, `match`, `if`, loops) enter block continuation (`... `) mode until an empty line submits the block. Unclosed `(`, `[`, or `{` delimiters (ignoring strings with escapes and `#` comments) automatically continue until balanced.
- **Error Recovery:** Lex, parse, type, or runtime errors print diagnostics and unwind cleanly without terminating the REPL session or corrupting earlier definitions.
- **Exiting:** Enter `exit`, `quit`, `exit()`, `quit()`, or press `Ctrl+D` (`EOF`).
