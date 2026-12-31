# Machine-Readable Diagnostics (`--json`)

Pass `--json` anywhere on the command line (with `check`, `<file.mofo>`, `test`, or `--version`) to emit a single valid JSON object on `stdout` (nothing extra on `stderr`) with exit code `0` on success and `1` on failure.

This enables AI coding agents, editors, and CI scripts to parse exact failure stages and coordinates deterministically.

## Static Check (`mofo --json check <file.mofo>`)

Success (`exit 0`):

```json
{"ok":true,"command":"check","file":"program.mofo"}
```

Failure (`exit 1`):

```json
{"ok":false,"command":"check","file":"program.mofo","stage":"typecheck","error_type":"TypeError","line":1,"column":10,"message":"Type mismatch for variable 'x': expected 'int', got 'str'.","traceback":[]}
```

## Program Execution (`mofo --json <file.mofo>`)

Success (`exit 0`) captures every `printf` line cleanly in `"output"`:

```json
{"ok":true,"command":"run","file":"program.mofo","output":["Hello","42"]}
```

Runtime failure (`exit 1`) includes the faulting `"line"`, `"column"`, and call-stack `"traceback"` (outermost caller to innermost frame; `[]` at top level):

```json
{"ok":false,"command":"run","file":"program.mofo","stage":"runtime","error_type":"ZeroDivisionError","line":2,"column":5,"message":"ZeroDivisionError: integer division or modulo by zero","traceback":[{"name":"<main>","line":8,"column":1},{"name":"outer","line":5,"column":5},{"name":"inner","line":2,"column":5}]}
```

## Test Runner (`mofo --json test [path] [--filter <substring>]`)

```json
{"ok":true,"command":"test","target":"path","summary":{"total":1,"passed":1,"failed":0},"filter":"addition","filtered_out":2,"file_errors":[],"tests":[{"file":"path/suite.mofo","name":"test_addition","passed":true,"error":null}]}
```

When `--filter` is omitted, `"filter"` is `null` and `"filtered_out"` is `0`. If any test fails or a file fails compilation, `"ok"` is `false`, `"error"` holds `{"stage":...,"error_type":...,"line":...,"column":...,"message":...}`, and the process exits with code `1`.
