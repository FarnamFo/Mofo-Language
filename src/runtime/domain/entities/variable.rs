use std::fmt;

use crate::shared::enums::DataType;

/// Runtime value stored in variables and produced by expressions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Type(DataType),
}

impl Value {
    /// Returns the static `DataType` corresponding to this value.
    pub fn data_type(&self) -> DataType {
        match self {
            Self::Str(_) => DataType::Str,
            Self::Int(_) => DataType::Int,
            Self::Bool(_) => DataType::Bool,
            Self::Type(_) => DataType::Type,
        }
    }

    /// Evaluates Python-like truthiness (`False`, `0`, and `""` are falsy).
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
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
            Self::Bool(b) => f.write_str(if *b { "True" } else { "False" }),
            Self::Type(dt) => write!(f, "<class '{}'>", dt),
        }
    }
}

/// Stored variable binding inside the runtime symbol table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableRecord {
    pub name: String,
    pub data_type: DataType,
    pub value: Value,
}
