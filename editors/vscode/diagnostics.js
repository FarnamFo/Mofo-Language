"use strict";

/**
 * Parses single-line JSON output emitted by `mofo --json check <file>`.
 * Returns `{ ok: boolean, diagnostics: Array<{ line0, col0, message, code, source }> }`.
 */
function parseCheckJson(stdout) {
  const trimmed = (stdout || "").trim();
  if (!trimmed) {
    return { ok: true, diagnostics: [] };
  }

  let payload;
  try {
    payload = JSON.parse(trimmed);
  } catch {
    return { ok: true, diagnostics: [] };
  }

  if (payload.ok) {
    return { ok: true, diagnostics: [] };
  }

  const line0 =
    typeof payload.line === "number" && payload.line > 0 ? payload.line - 1 : 0;
  const col0 =
    typeof payload.column === "number" && payload.column > 0
      ? payload.column - 1
      : 0;
  const stage = payload.stage || "check";
  const errorType = payload.error_type || "MofoError";
  const message = payload.message || "Mofo check failed.";

  return {
    ok: false,
    diagnostics: [
      {
        line0,
        col0,
        message: `${errorType}: ${message}`,
        code: errorType,
        source: `mofo (${stage})`,
      },
    ],
  };
}

module.exports = { parseCheckJson };
