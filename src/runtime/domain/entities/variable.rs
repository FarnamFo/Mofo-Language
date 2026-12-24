use std::fmt;

use crate::shared::enums::DataType;

/// Runtime value stored in variables and produced by expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Type(DataType),
}

impl Value {
    /// Returns the static `DataType` corresponding to this value.
    pub fn data_type(&self) -> DataType {
        match self {
            Self::Str(_) => DataType::Str,
            Self::Int(_) => DataType::Int,
            Self::Float(_) => DataType::Float,
            Self::Bool(_) => DataType::Bool,
            Self::Type(_) => DataType::Type,
        }
    }

    /// Evaluates Python-like truthiness (`False`, `0`, `0.0`, and `""` are falsy).
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::Float(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty(),
            Self::Type(_) => true,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Str(s) => f.write_str(s),
            Self::Int(n) => write!(f, "{}", n),
            Self::Float(n) => {
                if n.is_nan() {
                    f.write_str("nan")
                } else if n.is_infinite() {
                    f.write_str(if n.is_sign_negative() { "-inf" } else { "inf" })
                } else {
                    let s = format!("{}", n);
                    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                        write!(f, "{}.0", s)
                    } else {
                        f.write_str(&s)
                    }
                }
            }
            Self::Bool(b) => f.write_str(if *b { "True" } else { "False" }),
            Self::Type(dt) => write!(f, "<class '{}'>", dt),
        }
    }
}

/// Stored variable binding inside the runtime symbol table.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableRecord {
    pub name: String,
    pub data_type: DataType,
    pub value: Value,
}
