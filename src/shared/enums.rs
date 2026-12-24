use std::fmt;
use std::str::FromStr;

/// Cross-cutting static type identifiers supported by Mofo Language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataType {
    Str,
    Int,
    Float,
    Bool,
    Type,
    List(Box<DataType>),
}

impl DataType {
    /// Returns a human-readable type name string.
    pub fn as_string(&self) -> String {
        match self {
            Self::Str => "str".to_string(),
            Self::Int => "int".to_string(),
            Self::Float => "float".to_string(),
            Self::Bool => "bool".to_string(),
            Self::Type => "type".to_string(),
            Self::List(inner) => format!("list[{}]", inner),
        }
    }
}

impl fmt::Display for DataType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Str => f.write_str("str"),
            Self::Int => f.write_str("int"),
            Self::Float => f.write_str("float"),
            Self::Bool => f.write_str("bool"),
            Self::Type => f.write_str("type"),
            Self::List(inner) => write!(f, "list[{}]", inner),
        }
    }
}

impl FromStr for DataType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "str" => Ok(Self::Str),
            "int" => Ok(Self::Int),
            "float" => Ok(Self::Float),
            "bool" => Ok(Self::Bool),
            "type" => Ok(Self::Type),
            other => {
                if let Some(rest) = other.strip_prefix("list[").and_then(|r| r.strip_suffix(']')) {
                    let inner = Self::from_str(rest)?;
                    return Ok(Self::List(Box::new(inner)));
                }
                Err(format!("Unsupported type '{}'.", other))
            }
        }
    }
}
