"use strict";

const { execFile } = require("child_process");
const vscode = require("vscode");
const { parseCheckJson } = require("./diagnostics");

function runMofoCheck(document, collection) {
  if (!document || document.languageId !== "mofo" || document.uri.scheme !== "file") {
    return;
  }

  const config = vscode.workspace.getConfiguration("mofo", document.uri);
  if (!config.get("checkOnSave", true)) {
    collection.delete(document.uri);
    return;
  }

  const executable = config.get("executablePath", "mofo");
  execFile(
    executable,
    ["--json", "check", document.fileName],
    { timeout: 5000 },
    (err, stdout) => {
      if (err && err.code === "ENOENT") {
        return;
      }

      const parsed = parseCheckJson(stdout);
      if (parsed.ok) {
        collection.set(document.uri, []);
        return;
      }

      const vsDiagnostics = parsed.diagnostics.map((item) => {
        const lineCount = Math.max(1, document.lineCount);
        const safeLine = Math.min(item.line0, lineCount - 1);
        const lineText = document.lineAt(safeLine).text;
        const startCol = Math.min(item.col0, lineText.length);
        const endCol = Math.min(lineText.length, Math.max(startCol + 1, startCol + 8));
        const range = new vscode.Range(safeLine, startCol, safeLine, endCol);

        const diag = new vscode.Diagnostic(
          range,
          item.message,
          vscode.DiagnosticSeverity.Error
        );
        diag.code = item.code;
        diag.source = item.source;
        return diag;
      });

      collection.set(document.uri, vsDiagnostics);
    }
  );
}

function activate(context) {
  const collection = vscode.languages.createDiagnosticCollection("mofo");
  context.subscriptions.push(collection);

  for (const doc of vscode.workspace.textDocuments) {
    runMofoCheck(doc, collection);
  }

  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument((doc) => runMofoCheck(doc, collection)),
    vscode.workspace.onDidSaveTextDocument((doc) => runMofoCheck(doc, collection)),
    vscode.workspace.onDidCloseTextDocument((doc) => collection.delete(doc.uri)),
    vscode.window.onDidChangeActiveTextEditor((editor) => {
      if (editor) {
        runMofoCheck(editor.document, collection);
      }
    })
  );
}

function deactivate() {}

module.exports = { activate, deactivate };
