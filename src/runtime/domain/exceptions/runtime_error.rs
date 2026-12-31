use std::fmt;

use crate::shared::enums::DataType;
use crate::shared::errors::{SourceSpan, StackFrameInfo};

/// Domain errors raised while executing a Mofo program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    UndefinedVariable(String),
    UndefinedFunction(String),
    ArityMismatch {
        name: String,
        expected: usize,
        actual: usize,
    },
    UnsupportedType {
        name: String,
        var_type: String,
    },
    TypeMismatch {
        name: String,
        expected: DataType,
        actual: DataType,
    },
    ReturnTypeMismatch {
        name: String,
        expected: DataType,
        actual: DataType,
    },
    MissingReturnValue {
        name: String,
        expected: DataType,
    },
    UnexpectedReturnValue {
        name: String,
    },
    VoidFunctionUsedAsValue {
        name: String,
    },
    PreconditionError {
        name: String,
        clause_index: usize,
    },
    PostconditionError {
        name: String,
        clause_index: usize,
    },
    AssertionError(String),
    IndexError(String),
    KeyError(String),
    RecursionLimitExceeded,
    InvalidOperatorTypes {
        op: &'static str,
        left: DataType,
        right: DataType,
    },
    InvalidUnaryOperatorType {
        op: &'static str,
        actual: DataType,
    },
    InvalidArgumentType {
        func: &'static str,
        expected: &'static str,
        actual: DataType,
    },
    ControlFlow(String),
    ValueError(String),
    DivisionByZero,
    ArithmeticOverflow(String),
    OutputFailure(String),
    InputFailure(String),
    IoError(String),
    Traced {
        error: Box<RuntimeError>,
        span: Option<SourceSpan>,
        traceback: Vec<StackFrameInfo>,
    },
}

impl RuntimeError {
    /// Attaches a faulting source span and call-stack traceback unless empty or already traced.
    pub fn with_trace(self, span: Option<SourceSpan>, traceback: Vec<StackFrameInfo>) -> Self {
        if span.is_none() && traceback.is_empty() {
            return self;
        }
        match self {
            Self::Traced { .. } => self,
            other => Self::Traced {
                error: Box::new(other),
                span,
                traceback,
            },
        }
    }

    /// Returns the underlying untraced `RuntimeError` variant.
    pub fn inner(&self) -> &Self {
        match self {
            Self::Traced { error, .. } => error.inner(),
            other => other,
        }
    }

    /// Returns the faulting source span, if recorded.
    pub fn span(&self) -> Option<SourceSpan> {
        match self {
            Self::Traced { span, .. } => *span,
            _ => None,
        }
    }

    /// Returns the recorded runtime call-stack frames (outermost to innermost).
    pub fn traceback(&self) -> &[StackFrameInfo] {
        match self {
            Self::Traced { traceback, .. } => traceback,
            _ => &[],
        }
    }

    /// Returns a canonical machine-readable error kind for structured diagnostics.
    pub fn error_type(&self) -> &'static str {
        match self {
            Self::Traced { error, .. } => error.error_type(),
            Self::UndefinedVariable(_) => "UndefinedVariable",
            Self::UndefinedFunction(_) => "UndefinedFunction",
            Self::ArityMismatch { .. } => "ArityMismatch",
            Self::UnsupportedType { .. } => "UnsupportedType",
            Self::TypeMismatch { .. } => "TypeMismatch",
            Self::ReturnTypeMismatch { .. } => "ReturnTypeMismatch",
            Self::MissingReturnValue { .. } => "MissingReturnValue",
            Self::UnexpectedReturnValue { .. } => "UnexpectedReturnValue",
            Self::VoidFunctionUsedAsValue { .. } => "VoidFunctionUsedAsValue",
            Self::InvalidOperatorTypes { .. } => "InvalidOperatorTypes",
            Self::InvalidUnaryOperatorType { .. } => "InvalidUnaryOperatorType",
            Self::InvalidArgumentType { .. } => "InvalidArgumentType",
            Self::ControlFlow(_) => "SyntaxError",
            Self::ValueError(_) => "ValueError",
            Self::DivisionByZero => "ZeroDivisionError",
            Self::ArithmeticOverflow(_) => "OverflowError",
            Self::PreconditionError { .. } => "PreconditionError",
            Self::PostconditionError { .. } => "PostconditionError",
            Self::AssertionError(_) => "AssertionError",
            Self::IndexError(_) => "IndexError",
            Self::KeyError(_) => "KeyError",
            Self::RecursionLimitExceeded => "RecursionError",
            Self::OutputFailure(_) => "OutputFailure",
            Self::InputFailure(_) => "InputFailure",
            Self::IoError(_) => "IoError",
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Traced { error, .. } => fmt::Display::fmt(error, f),
            Self::UndefinedVariable(name) => write!(f, "Undefined variable: {}", name),
            Self::UndefinedFunction(name) => write!(f, "Unknown function '{}'.", name),
            Self::ArityMismatch {
                name,
                expected,
                actual,
            } => write!(
                f,
                "{}() expected {} argument(s), got {}.",
                name, expected, actual
            ),
            Self::UnsupportedType { name, var_type } => {
                write!(f, "Unsupported type '{}' for variable '{}'.", var_type, name)
            }
            Self::TypeMismatch {
                name,
                expected,
                actual,
            } => write!(
                f,
                "Type mismatch for variable '{}': expected '{}', got '{}'.",
                name, expected, actual
            ),
            Self::ReturnTypeMismatch {
                name,
                expected,
                actual,
            } => write!(
                f,
                "Return type mismatch in {}(): expected '{}', got '{}'.",
                name, expected, actual
            ),
            Self::MissingReturnValue { name, expected } => write!(
                f,
                "{}() exited without returning a value of type '{}'.",
                name, expected
            ),
            Self::UnexpectedReturnValue { name } => write!(
                f,
                "{}() does not declare a return type and cannot return a value.",
                name
            ),
            Self::VoidFunctionUsedAsValue { name } => {
                write!(f, "Function '{}()' does not return a value.", name)
            }
            Self::PreconditionError { name, clause_index } => write!(
                f,
                "PreconditionError: {}() violated 'requires' contract #{}.",
                name,
                clause_index + 1
            ),
            Self::PostconditionError { name, clause_index } => write!(
                f,
                "PostconditionError: {}() violated 'ensures' contract #{}.",
                name,
                clause_index + 1
            ),
            Self::AssertionError(msg) => write!(f, "AssertionError: {}", msg),
            Self::IndexError(msg) => write!(f, "IndexError: {}", msg),
            Self::KeyError(msg) => write!(f, "KeyError: {}", msg),
            Self::RecursionLimitExceeded => {
                write!(f, "RecursionError: maximum recursion depth exceeded")
            }
            Self::InvalidOperatorTypes { op, left, right } => write!(
                f,
                "Unsupported operand type(s) for '{}': '{}' and '{}'.",
                op, left, right
            ),
            Self::InvalidUnaryOperatorType { op, actual } => {
                write!(f, "Bad operand type for unary '{}': '{}'.", op, actual)
            }
            Self::InvalidArgumentType {
                func,
                expected,
                actual,
            } => write!(
                f,
                "Invalid argument type for {}(): expected '{}', got '{}'.",
                func, expected, actual
            ),
            Self::ControlFlow(msg) => write!(f, "SyntaxError: {}", msg),
            Self::ValueError(msg) => write!(f, "ValueError: {}", msg),
            Self::DivisionByZero => {
                write!(f, "ZeroDivisionError: integer division or modulo by zero")
            }
            Self::ArithmeticOverflow(msg) => write!(f, "OverflowError: {}", msg),
            Self::OutputFailure(msg) => write!(f, "Output error: {}", msg),
            Self::InputFailure(msg) => write!(f, "Input error: {}", msg),
            Self::IoError(msg) => write!(f, "IoError: {}", msg),
        }
    }
}

impl std::error::Error for RuntimeError {}
