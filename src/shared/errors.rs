use std::fmt;

/// 1-based source location shared across compiler, runtime, and CLI diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpan {
    pub line: usize,
    pub column: usize,
}

impl SourceSpan {
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// Single frame in a runtime traceback (outermost caller to innermost faulting frame).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackFrameInfo {
    pub name: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

/// Structured diagnostic metadata for machine-readable (`--json`) output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticMeta {
    pub stage: &'static str,
    pub error_type: &'static str,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub detail: String,
    pub traceback: Vec<StackFrameInfo>,
}

impl DiagnosticMeta {
    /// Renders a human-readable traceback block when frames are present.
    pub fn format_traceback(&self) -> Option<String> {
        if self.traceback.is_empty() {
            return None;
        }
        let mut lines = vec!["Traceback (most recent call last):".to_string()];
        for frame in &self.traceback {
            let loc = match (frame.line, frame.column) {
                (Some(l), Some(c)) => format!(" (line {}, col {})", l, c),
                (Some(l), None) => format!(" (line {})", l),
                _ => String::new(),
            };
            lines.push(format!("  at {}{}", frame.name, loc));
        }
        Some(lines.join("\n"))
    }
}

/// Cross-cutting application error categories across bounded contexts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MofoError {
    Io(String),
    Compile(String),
    Runtime(String),
    CliUsage(String),
    Structured {
        display: String,
        meta: DiagnosticMeta,
    },
    Reported,
}

impl MofoError {
    /// Returns the CLI exit code associated with this error.
    pub fn exit_code(&self) -> i32 {
        1
    }

    /// Returns `true` when the diagnostic has already been emitted cleanly (e.g., JSON on stdout).
    pub fn is_silent(&self) -> bool {
        matches!(self, Self::Reported)
    }

    /// Formats this error for human CLI/REPL output, including runtime location and traceback when present.
    pub fn format_human(&self) -> String {
        if let Self::Structured { display, meta } = self {
            if meta.stage == "runtime" {
                let mut out = match (meta.line, meta.column) {
                    (Some(l), Some(c)) => format!("Execution Error at {}:{}: {}", l, c, meta.detail),
                    (Some(l), None) => format!("Execution Error at line {}: {}", l, meta.detail),
                    _ => display.clone(),
                };
                if let Some(tb) = meta.format_traceback() {
                    out.push('\n');
                    out.push_str(&tb);
                }
                return out;
            }
        }
        self.to_string()
    }

    /// Returns structured diagnostic metadata for JSON serialization.
    pub fn diagnostic(&self) -> DiagnosticMeta {
        match self {
            Self::Io(msg) => DiagnosticMeta {
                stage: "io",
                error_type: "IoError",
                line: None,
                column: None,
                detail: msg.clone(),
                traceback: Vec::new(),
            },
            Self::Compile(msg) => DiagnosticMeta {
                stage: "compile",
                error_type: "CompileError",
                line: None,
                column: None,
                detail: msg.clone(),
                traceback: Vec::new(),
            },
            Self::Runtime(msg) => DiagnosticMeta {
                stage: "runtime",
                error_type: "RuntimeError",
                line: None,
                column: None,
                detail: msg.clone(),
                traceback: Vec::new(),
            },
            Self::CliUsage(msg) => DiagnosticMeta {
                stage: "cli",
                error_type: "CliUsageError",
                line: None,
                column: None,
                detail: msg.clone(),
                traceback: Vec::new(),
            },
            Self::Structured { meta, .. } => meta.clone(),
            Self::Reported => DiagnosticMeta {
                stage: "cli",
                error_type: "ReportedError",
                line: None,
                column: None,
                detail: String::new(),
                traceback: Vec::new(),
            },
        }
    }
}

impl fmt::Display for MofoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "Error reading file: {}", msg),
            Self::Compile(msg) => write!(f, "{}", msg),
            Self::Runtime(msg) => write!(f, "Execution Error: {}", msg),
            Self::CliUsage(msg) => write!(f, "{}", msg),
            Self::Structured { display, .. } => f.write_str(display),
            Self::Reported => Ok(()),
        }
    }
}

impl std::error::Error for MofoError {}
