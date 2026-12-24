# Safe Nullability (`Option[T]` & `None`)

Mofo eliminates unexpected `NoneType` runtime crashes by separating non-nullable types (`T`) from optional values (`Option[T]`). A variable declared with `int` or `str` can **never** hold `None`; values that may be absent must declare `Option[T]`.

## Declaring & Promoting Optional Values

- `None` matches any `Option[T]`.
- Any value of type `T` promotes automatically to `Option[T]` on assignment, function call, or `return`.
- Attempting to assign `None` to `int` or pass `Option[int]` where `int` is required fails statically in `mofo check`.

```mofo
nickname: Option[str] = None
age_opt: Option[int] = 42

printf(nickname)    # None
printf(age_opt)     # 42
```

## Flow-Sensitive Narrowing (`if x != None:` & Guards)

`TypeCheckerService` narrows `Option[T]` to `T` automatically after null checks:
1. Inside `if x != None:` (or `if a != None and b != None:`).
2. Inside the `else:` branch of `if x == None:`.
3. For the remainder of a block after an early-exiting guard (`if x == None: return ...`).
4. Inside a function body when `requires x != None` is declared.

```mofo
def safe_lookup(board: dict[str, int], player: str) -> int:
    found: Option[int] = getf(board, player)
    if found == None:
        return 0
    return found + 10

def double_if_present(opt: Option[int]) -> int:
    if opt != None:
        return opt * 2
    else:
        return -1

scores: dict[str, int] = {"alice": 25}
printf(safe_lookup(scores, "alice"))   # 35
printf(safe_lookup(scores, "bob"))     # 0
printf(double_if_present(12))          # 24
printf(double_if_present(None))        # -1
```

## Safe Lookups & Unwrapping (`getf` & `unwrapf`)

- `getf(d, key) -> Option[V]`: Looks up `key` in `d: dict[K, V]`, returning `None` cleanly instead of raising `KeyError`.
- `unwrapf(opt[, default]) -> T`: Unwraps `opt: Option[T]` (returning `default` when `opt == None`, or raising `ValueError` if called with 1 argument on `None`).

```mofo
cfg: dict[str, str] = {"mode": "strict"}
printf(unwrapf(getf(cfg, "mode"), "default"))     # strict
printf(unwrapf(getf(cfg, "missing"), "default"))  # default
```
