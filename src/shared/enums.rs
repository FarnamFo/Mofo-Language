use std::collections::HashSet;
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
    None,
    List(Box<DataType>),
    Dict(Box<DataType>, Box<DataType>),
    Option(Box<DataType>),
    Result(Box<DataType>, Box<DataType>),
    Struct(String),
    Enum(String),
}

impl DataType {
    /// Returns `true` when this type can serve as a `dict[K, V]` key (`str`, `int`, or `bool`).
    pub fn is_valid_dict_key(&self) -> bool {
        matches!(self, Self::Str | Self::Int | Self::Bool)
    }

    /// Parses a type string allowing user-defined `struct` names from `known_structs`.
    pub fn from_str_with_structs(
        s: &str,
        known_structs: &HashSet<String>,
    ) -> Result<Self, String> {
        Self::from_str_with_user_types(s, known_structs, &HashSet::new())
    }

    /// Parses a type string allowing user-defined `struct` and `enum` names.
    pub fn from_str_with_user_types(
        s: &str,
        known_structs: &HashSet<String>,
        known_enums: &HashSet<String>,
    ) -> Result<Self, String> {
        let trimmed = s.trim();
        match trimmed {
            "str" => Ok(Self::Str),
            "int" => Ok(Self::Int),
            "float" => Ok(Self::Float),
            "bool" => Ok(Self::Bool),
            "type" => Ok(Self::Type),
            other => {
                if known_structs.contains(other) {
                    return Ok(Self::Struct(other.to_string()));
                }
                if known_enums.contains(other) {
                    return Ok(Self::Enum(other.to_string()));
                }
                if let Some(rest) = other.strip_prefix("list[").and_then(|r| r.strip_suffix(']')) {
                    let inner = Self::from_str_with_user_types(rest, known_structs, known_enums)?;
                    return Ok(Self::List(Box::new(inner)));
                }
                if let Some(rest) = other.strip_prefix("dict[").and_then(|r| r.strip_suffix(']')) {
                    if let Some((raw_k, raw_v)) = split_top_level_comma(rest) {
                        let key_type =
                            Self::from_str_with_user_types(raw_k, known_structs, known_enums)?;
                        if !key_type.is_valid_dict_key() {
                            return Err(format!(
                                "Unsupported dict key type '{}': keys must be 'str', 'int', or 'bool'.",
                                key_type
                            ));
                        }
                        let val_type =
                            Self::from_str_with_user_types(raw_v, known_structs, known_enums)?;
                        return Ok(Self::Dict(Box::new(key_type), Box::new(val_type)));
                    }
                }
                if let Some(rest) = other.strip_prefix("Option[").and_then(|r| r.strip_suffix(']')) {
                    let inner = Self::from_str_with_user_types(rest, known_structs, known_enums)?;
                    if matches!(inner, Self::Option(_)) {
                        return Err("Nested 'Option[Option[...]]' is not supported.".to_string());
                    }
                    return Ok(Self::Option(Box::new(inner)));
                }
                if let Some(rest) = other.strip_prefix("Result[").and_then(|r| r.strip_suffix(']')) {
                    if let Some((raw_ok, raw_err)) = split_top_level_comma(rest) {
                        let ok_type =
                            Self::from_str_with_user_types(raw_ok, known_structs, known_enums)?;
                        let err_type =
                            Self::from_str_with_user_types(raw_err, known_structs, known_enums)?;
                        return Ok(Self::Result(Box::new(ok_type), Box::new(err_type)));
                    }
                }
                Err(format!("Unsupported type '{}'.", other))
            }
        }
    }

    /// Returns a human-readable type name string.
    pub fn as_string(&self) -> String {
        match self {
            Self::Str => "str".to_string(),
            Self::Int => "int".to_string(),
            Self::Float => "float".to_string(),
            Self::Bool => "bool".to_string(),
            Self::Type => "type".to_string(),
            Self::None => "None".to_string(),
            Self::List(inner) => format!("list[{}]", inner),
            Self::Dict(k, v) => format!("dict[{}, {}]", k, v),
            Self::Option(inner) => format!("Option[{}]", inner),
            Self::Result(ok, err) => format!("Result[{}, {}]", ok, err),
            Self::Struct(name) | Self::Enum(name) => name.clone(),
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
            Self::None => f.write_str("None"),
            Self::List(inner) => write!(f, "list[{}]", inner),
            Self::Dict(k, v) => write!(f, "dict[{}, {}]", k, v),
            Self::Option(inner) => write!(f, "Option[{}]", inner),
            Self::Result(ok, err) => write!(f, "Result[{}, {}]", ok, err),
            Self::Struct(name) | Self::Enum(name) => f.write_str(name),
        }
    }
}

impl FromStr for DataType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_str_with_structs(s, &HashSet::new())
    }
}

fn split_top_level_comma(s: &str) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return Some((&s[..idx], &s[idx + 1..])),
            _ => {}
        }
    }
    None
}
