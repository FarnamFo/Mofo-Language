use std::fmt;

/// Structured diagnostic metadata for machine-readable (`--json`) output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticMeta {
    pub stage: &'static str,
    pub error_type: &'static str,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub detail: String,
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

    /// Returns structured diagnostic metadata for JSON serialization.
    pub fn diagnostic(&self) -> DiagnosticMeta {
        match self {
            Self::Io(msg) => DiagnosticMeta {
                stage: "io",
                error_type: "IoError",
                line: None,
                column: None,
                detail: msg.clone(),
            },
            Self::Compile(msg) => DiagnosticMeta {
                stage: "compile",
                error_type: "CompileError",
                line: None,
                column: None,
                detail: msg.clone(),
            },
            Self::Runtime(msg) => DiagnosticMeta {
                stage: "runtime",
                error_type: "RuntimeError",
                line: None,
                column: None,
                detail: msg.clone(),
            },
            Self::CliUsage(msg) => DiagnosticMeta {
                stage: "cli",
                error_type: "CliUsageError",
                line: None,
                column: None,
                detail: msg.clone(),
            },
            Self::Structured { meta, .. } => meta.clone(),
            Self::Reported => DiagnosticMeta {
                stage: "cli",
                error_type: "ReportedError",
                line: None,
                column: None,
                detail: String::new(),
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
