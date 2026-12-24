use std::fmt;
use std::sync::{Arc, Mutex};

use crate::shared::enums::DataType;

/// Shared mutable list payload with optional static element type metadata.
#[derive(Debug, Clone)]
pub struct ListData {
    pub elem_type: Option<DataType>,
    pub items: Arc<Mutex<Vec<Value>>>,
}

impl ListData {
    pub fn new(elem_type: Option<DataType>, items: Vec<Value>) -> Self {
        Self {
            elem_type,
            items: Arc::new(Mutex::new(items)),
        }
    }
}

impl PartialEq for ListData {
    fn eq(&self, other: &Self) -> bool {
        let lhs = self.items.lock().expect("list lock poisoned");
        let rhs = other.items.lock().expect("list lock poisoned");
        *lhs == *rhs
    }
}

/// Runtime value stored in variables and produced by expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Type(DataType),
    List(ListData),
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
            Self::List(list) => {
                if let Some(elem) = &list.elem_type {
                    DataType::List(Box::new(elem.clone()))
                } else {
                    let guard = list.items.lock().expect("list lock poisoned");
                    let inferred = guard
                        .first()
                        .map(Value::data_type)
                        .unwrap_or(DataType::Type);
                    DataType::List(Box::new(inferred))
                }
            }
        }
    }

    /// Evaluates Python-like truthiness (`False`, `0`, `0.0`, `""`, and `[]` are falsy).
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::Float(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty(),
            Self::Type(_) => true,
            Self::List(list) => !list.items.lock().expect("list lock poisoned").is_empty(),
        }
    }

    /// Annotates an empty or untyped list with its declared element type.
    pub fn apply_expected_type(&mut self, expected: &DataType) {
        if let (Self::List(list), DataType::List(inner)) = (self, expected) {
            if list.elem_type.is_none() {
                list.elem_type = Some((**inner).clone());
            }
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
            Self::List(list) => {
                let guard = list.items.lock().expect("list lock poisoned");
                f.write_str("[")?;
                for (i, item) in guard.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    match item {
                        Self::Str(s) => write!(f, "'{}'", s)?,
                        other => write!(f, "{}", other)?,
                    }
                }
                f.write_str("]")
            }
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
