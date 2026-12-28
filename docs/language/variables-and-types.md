# Variables & Static Types

Mofo is **statically typed** with mandatory explicit type annotations on variable declarations. Once a variable is declared with a type, that type cannot change during reassignment.

## Comments

Use `#` for full-line or inline comments (ignored outside string literals):

```mofo
# This is a full-line comment
greeting: str = "Hello, Variable!" # Inline comment
printf(greeting)
```

## Primitive & Built-in Types

| Type | Description | Example Literal | `typef(...)` Output |
| --- | --- | --- | --- |
| `str` | UTF-8 string (supports `\n`, `\r`, `\t`, `\"`, `\\`) | `"Mofo"` | `<class 'str'>` |
| `int` | Signed 64-bit integer | `42`, `-5` | `<class 'int'>` |
| `float` | 64-bit IEEE float | `3.14159` | `<class 'float'>` |
| `bool` | Boolean value | `True`, `False` | `<class 'bool'>` |
| `type` | First-class runtime type tag | `typef(42)` | `<class 'type'>` |
| `list[T]` | Homogeneous typed mutable list | `[10, 20, 30]` | `<class 'list'>` |
| `dict[K, V]` | Homogeneous typed mutable dictionary | `{"a": 1}` | `<class 'dict'>` |
| `Option[T]` | Safe nullable wrapper (`T` or `None`) | `None` | `<class 'None'>` / `<class 'T'>` |
| `Result[T, E]` | Checked success/error wrapper (`Ok` / `Err`) | `Ok(1)` / `Err("no")` | `<class 'Result[int, str]'>` |
| `enum Name` | Algebraic sum type with unit/payload variants | `Color.Red` | `<class 'Color'>` |

## Variable Declarations

Syntax:

```text
variable_name: type = value
```

Examples:

```mofo
my_var: str = "Hello, Variable!"
age: int = 25
offset: int = -5
pi: float = 3.14159
active: bool = True

printf(my_var)
printf(age)
printf(offset)
```

Declaring a variable without `: type` (e.g. `x = 10` on first assignment) is a **compile-time parse error**. Identifiers may start with a letter or underscore `_` and contain letters, digits, or `_`.

## Inspecting Types (`typef`)

`typef(expr)` returns a first-class value of type `type`:

```mofo
name: str = "Mofo"
age: int = 25
t: type = typef(age)

printf(typef(name))  # <class 'str'>
printf(t)            # <class 'int'>
printf(typef(t))     # <class 'type'>
```

## Reassignment & Compound Assignment

Once declared, a variable can be reassigned with `=` or updated with compound operators (`+=`, `-=`, `*=`, `/=`, `//=`, `%=`, `**=`):

```mofo
count: int = 10
count = count + 5
count *= 2
printf(count)        # 30

label: str = "Mofo"
label += " v0.5"
printf(label)        # Mofo v0.5
```

Type safety is strictly enforced:
- Reassigning `count = "abc"` fails static type checking (`TypeError`).
- `count /= 2` fails static type checking when `count` is declared as `int`, because `/` produces `float`! Declare `ratio: float = 10.0` before using `/=`.
