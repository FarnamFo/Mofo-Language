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
- **Persistent State:** Declared variables and functions remain live across subsequent prompts.
- **Bare Expressions:** Entering an expression such as `2 + 3` or `square(6)` evaluates and prints its result directly without requiring `printf(...)`.
- **Multi-Line Blocks:** Lines ending with `:` or containing unclosed `(` parentheses automatically enter continuation (`... `) mode. Submit an empty line to execute the block.
- **Error Recovery:** Lex, parse, type, or runtime errors print diagnostics without terminating the REPL session.
- **Exiting:** Enter `exit`, `quit`, `exit()`, `quit()`, or press `Ctrl+D` (`EOF`).
