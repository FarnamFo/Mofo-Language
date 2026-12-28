use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use crate::shared::enums::DataType;

/// Hashable key wrapper for runtime `dict[K, V]` lookups.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DictKey {
    Str(String),
    Int(i64),
    Bool(bool),
}

impl DictKey {
    pub fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Str(s) => Some(Self::Str(s.clone())),
            Value::Int(n) => Some(Self::Int(*n)),
            Value::Bool(b) => Some(Self::Bool(*b)),
            _ => None,
        }
    }
}

/// Insertion-ordered backing store for runtime `dict[K, V]`.
#[derive(Debug, Clone, Default)]
pub struct DictInner {
    pub order: Vec<(Value, Value)>,
    pub index: HashMap<DictKey, usize>,
}

impl DictInner {
    pub fn get(&self, key: &DictKey) -> Option<&Value> {
        self.index.get(key).map(|&pos| &self.order[pos].1)
    }

    pub fn insert(&mut self, key_val: Value, dict_key: DictKey, val: Value) {
        if let Some(&pos) = self.index.get(&dict_key) {
            self.order[pos].1 = val;
        } else {
            let pos = self.order.len();
            self.index.insert(dict_key, pos);
            self.order.push((key_val, val));
        }
    }
}

/// Shared mutable dictionary payload with optional static key/value metadata.
#[derive(Debug, Clone)]
pub struct DictData {
    pub key_type: Option<DataType>,
    pub val_type: Option<DataType>,
    pub inner: Arc<Mutex<DictInner>>,
}

impl DictData {
    pub fn new(key_type: Option<DataType>, val_type: Option<DataType>) -> Self {
        Self {
            key_type,
            val_type,
            inner: Arc::new(Mutex::new(DictInner::default())),
        }
    }
}

impl PartialEq for DictData {
    fn eq(&self, other: &Self) -> bool {
        let lhs = self.inner.lock().expect("dict lock poisoned");
        let rhs = other.inner.lock().expect("dict lock poisoned");
        if lhs.order.len() != rhs.order.len() {
            return false;
        }
        for (k, v) in &lhs.order {
            let Some(dk) = DictKey::from_value(k) else {
                return false;
            };
            match rhs.get(&dk) {
                Some(rv) if rv == v => {}
                _ => return false,
            }
        }
        true
    }
}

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

/// Shared mutable struct instance payload preserving field order.
#[derive(Debug, Clone)]
pub struct StructData {
    pub struct_name: String,
    pub fields: Arc<Mutex<Vec<(String, Value)>>>,
}

impl StructData {
    pub fn new(struct_name: String, fields: Vec<(String, Value)>) -> Self {
        Self {
            struct_name,
            fields: Arc::new(Mutex::new(fields)),
        }
    }
}

impl PartialEq for StructData {
    fn eq(&self, other: &Self) -> bool {
        if self.struct_name != other.struct_name {
            return false;
        }
        let lhs = self.fields.lock().expect("struct lock poisoned");
        let rhs = other.fields.lock().expect("struct lock poisoned");
        *lhs == *rhs
    }
}

/// Tagged `Result[T, E]` value carrying optional static type annotations.
#[derive(Debug, Clone)]
pub enum ResultData {
    Ok {
        value: Box<Value>,
        ok_type: Option<DataType>,
        err_type: Option<DataType>,
    },
    Err {
        error: Box<Value>,
        ok_type: Option<DataType>,
        err_type: Option<DataType>,
    },
}

impl PartialEq for ResultData {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ok { value: a, .. }, Self::Ok { value: b, .. }) => a == b,
            (Self::Err { error: a, .. }, Self::Err { error: b, .. }) => a == b,
            _ => false,
        }
    }
}

/// Tagged `enum` sum-type value carrying optional positional payload fields.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumData {
    pub enum_name: String,
    pub variant: String,
    pub payload: Vec<Value>,
}

/// Runtime value stored in variables and produced by expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Type(DataType),
    None,
    List(ListData),
    Dict(DictData),
    Result(ResultData),
    Struct(StructData),
    Enum(EnumData),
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
            Self::None => DataType::None,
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
            Self::Dict(dict) => {
                if let (Some(k), Some(v)) = (&dict.key_type, &dict.val_type) {
                    DataType::Dict(Box::new(k.clone()), Box::new(v.clone()))
                } else {
                    let guard = dict.inner.lock().expect("dict lock poisoned");
                    let k = guard
                        .order
                        .first()
                        .map(|(k, _)| k.data_type())
                        .unwrap_or(DataType::Str);
                    let v = guard
                        .order
                        .first()
                        .map(|(_, v)| v.data_type())
                        .unwrap_or(DataType::Type);
                    DataType::Dict(Box::new(k), Box::new(v))
                }
            }
            Self::Result(res) => match res {
                ResultData::Ok {
                    value,
                    ok_type,
                    err_type,
                } => DataType::Result(
                    Box::new(ok_type.clone().unwrap_or_else(|| value.data_type())),
                    Box::new(err_type.clone().unwrap_or(DataType::Type)),
                ),
                ResultData::Err {
                    error,
                    ok_type,
                    err_type,
                } => DataType::Result(
                    Box::new(ok_type.clone().unwrap_or(DataType::Type)),
                    Box::new(err_type.clone().unwrap_or_else(|| error.data_type())),
                ),
            },
            Self::Struct(s) => DataType::Struct(s.struct_name.clone()),
            Self::Enum(e) => DataType::Enum(e.enum_name.clone()),
        }
    }

    /// Evaluates Python-like truthiness (`False`, `0`, `0.0`, `""`, `[]`, `{}`, and `None` are falsy).
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::Float(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty(),
            Self::Type(_) | Self::Struct(_) | Self::Result(_) | Self::Enum(_) => true,
            Self::None => false,
            Self::List(list) => !list.items.lock().expect("list lock poisoned").is_empty(),
            Self::Dict(dict) => !dict.inner.lock().expect("dict lock poisoned").order.is_empty(),
        }
    }

    /// Returns `true` when this runtime value satisfies the declared static `DataType`.
    pub fn matches_type(&self, expected: &DataType) -> bool {
        match expected {
            DataType::Option(inner) => {
                matches!(self, Self::None) || self.matches_type(inner)
            }
            DataType::Result(exp_ok, exp_err) => {
                if let Self::Result(res) = self {
                    match res {
                        ResultData::Ok {
                            value, err_type, ..
                        } => {
                            value.matches_type(exp_ok)
                                && err_type.as_ref().is_none_or(|et| et == exp_err.as_ref())
                        }
                        ResultData::Err { error, ok_type, .. } => {
                            error.matches_type(exp_err)
                                && ok_type.as_ref().is_none_or(|ot| ot == exp_ok.as_ref())
                        }
                    }
                } else {
                    false
                }
            }
            DataType::List(expected_inner) => {
                if let Self::List(list) = self {
                    match &list.elem_type {
                        Some(actual_inner) => actual_inner == expected_inner.as_ref(),
                        None => true,
                    }
                } else {
                    false
                }
            }
            DataType::Dict(exp_k, exp_v) => {
                if let Self::Dict(dict) = self {
                    match (&dict.key_type, &dict.val_type) {
                        (Some(ak), Some(av)) => ak == exp_k.as_ref() && av == exp_v.as_ref(),
                        _ => true,
                    }
                } else {
                    false
                }
            }
            _ => self.data_type() == *expected,
        }
    }

    /// Annotates an empty or untyped collection with its declared static element/key-value types.
    pub fn apply_expected_type(&mut self, expected: &DataType) {
        if let DataType::Option(inner) = expected {
            if !matches!(self, Self::None) {
                self.apply_expected_type(inner);
            }
            return;
        }
        match (self, expected) {
            (Self::List(list), DataType::List(inner)) => {
                let compatible_upgrade = match &list.elem_type {
                    None => true,
                    Some(actual) => {
                        matches!(
                            inner.as_ref(),
                            DataType::Option(opt_inner)
                                if actual == opt_inner.as_ref() || *actual == DataType::None
                        )
                    }
                };
                if compatible_upgrade {
                    list.elem_type = Some((**inner).clone());
                }
                let mut guard = list.items.lock().expect("list lock poisoned");
                for item in guard.iter_mut() {
                    item.apply_expected_type(inner);
                }
            }
            (Self::Dict(dict), DataType::Dict(k, v)) => {
                if dict.key_type.is_none() {
                    dict.key_type = Some((**k).clone());
                }
                let val_upgrade = match &dict.val_type {
                    None => true,
                    Some(actual) => {
                        matches!(
                            v.as_ref(),
                            DataType::Option(opt_inner)
                                if actual == opt_inner.as_ref() || *actual == DataType::None
                        )
                    }
                };
                if val_upgrade {
                    dict.val_type = Some((**v).clone());
                }
                let mut guard = dict.inner.lock().expect("dict lock poisoned");
                for (_, val) in guard.order.iter_mut() {
                    val.apply_expected_type(v);
                }
            }
            (Self::Result(res), DataType::Result(exp_ok, exp_err)) => match res {
                ResultData::Ok {
                    value,
                    ok_type,
                    err_type,
                } => {
                    value.apply_expected_type(exp_ok);
                    if ok_type.is_none() {
                        *ok_type = Some((**exp_ok).clone());
                    }
                    if err_type.is_none() {
                        *err_type = Some((**exp_err).clone());
                    }
                }
                ResultData::Err {
                    error,
                    ok_type,
                    err_type,
                } => {
                    error.apply_expected_type(exp_err);
                    if ok_type.is_none() {
                        *ok_type = Some((**exp_ok).clone());
                    }
                    if err_type.is_none() {
                        *err_type = Some((**exp_err).clone());
                    }
                }
            },
            _ => {}
        }
    }
}

fn fmt_repr(value: &Value, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match value {
        Value::Str(s) => write!(f, "'{}'", s),
        other => write!(f, "{}", other),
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
            Self::None => f.write_str("None"),
            Self::List(list) => {
                let guard = list.items.lock().expect("list lock poisoned");
                f.write_str("[")?;
                for (i, item) in guard.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    fmt_repr(item, f)?;
                }
                f.write_str("]")
            }
            Self::Dict(dict) => {
                let guard = dict.inner.lock().expect("dict lock poisoned");
                f.write_str("{")?;
                for (i, (k, v)) in guard.order.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    fmt_repr(k, f)?;
                    f.write_str(": ")?;
                    fmt_repr(v, f)?;
                }
                f.write_str("}")
            }
            Self::Result(res) => match res {
                ResultData::Ok { value, .. } => {
                    f.write_str("Ok(")?;
                    fmt_repr(value, f)?;
                    f.write_str(")")
                }
                ResultData::Err { error, .. } => {
                    f.write_str("Err(")?;
                    fmt_repr(error, f)?;
                    f.write_str(")")
                }
            },
            Self::Struct(s) => {
                let guard = s.fields.lock().expect("struct lock poisoned");
                write!(f, "{}(", s.struct_name)?;
                for (i, (name, val)) in guard.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{}=", name)?;
                    fmt_repr(val, f)?;
                }
                f.write_str(")")
            }
            Self::Enum(e) => {
                write!(f, "{}.{}", e.enum_name, e.variant)?;
                if !e.payload.is_empty() {
                    f.write_str("(")?;
                    for (i, val) in e.payload.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        fmt_repr(val, f)?;
                    }
                    f.write_str(")")?;
                }
                Ok(())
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
