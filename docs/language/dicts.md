# Typed Dictionaries (`dict[K, V]`)

Mofo provides insertion-ordered, homogeneous typed hash maps parameterized by key type `K` and value type `V`: `dict[K, V]`.

## Key Types & Empty Literals

Valid key types `K` are `str`, `int`, and `bool`. Value types `V` may be any Mofo type, including nested collections such as `dict[str, list[int]]`.

```mofo
scores: dict[str, int] = {"alice": 10, "bob": 20}
empty_map: dict[int, str] = {}
groups: dict[str, list[int]] = {"evens": [2, 4], "empty": []}

printf(scores)
printf(lenf(scores))
```

> **Empty Dictionaries:** Just like `[]`, an untyped `{}` literal requires a typed target (`d: dict[str, int] = {}`, a parameter, or a `-> dict[K, V]` return). Untyped `printf({})` fails `mofo check`.

## Lookup, Insertion, Iteration & Built-ins

- Read by key with `d[k]` (raises `KeyError` at runtime if missing).
- Insert or overwrite with `d[k] = v` or compound update `d[k] += delta`.
- Check key membership with `k in d` and `k not in d`.
- Iterate keys in insertion order with `for k in d:`.
- Inspect keys and values as lists via `keysf(d) -> list[K]` and `valuesf(d) -> list[V]`.
- Measure entry count with `lenf(d) -> int`.

```mofo
def add_score(board: dict[str, int], player: str, delta: int):
    requires delta >= 0
    ensures player in board
    if player in board:
        board[player] += delta
    else:
        board[player] = delta

scores: dict[str, int] = {"alice": 10}
add_score(scores, "alice", 5)
add_score(scores, "bob", 12)

printf(keysf(scores))       # ['alice', 'bob']
printf(valuesf(scores))     # [15, 12]
printf(typef(scores))       # <class 'dict[str, int]'>

for name in scores:
    printf(name + ":" + strf(scores[name]))
```

## Shared Reference Semantics

Dictionaries are mutable reference values: passing a `dict[K, V]` into a function mutates the shared map in place.
