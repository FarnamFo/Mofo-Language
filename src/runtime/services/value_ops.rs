use std::cmp::Ordering;

use crate::runtime::domain::entities::instruction::{
    RuntimeBinaryOp, RuntimeBuiltin, RuntimeCompareOp, RuntimeUnaryOp,
};
use crate::runtime::domain::entities::variable::{DictKey, ListData, ResultData, Value};
use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::ports::env_provider::EnvProvider;
use crate::runtime::ports::file_system::FileSystem;
use crate::runtime::ports::input_reader::InputReader;
use crate::runtime::ports::output_writer::OutputWriter;
use crate::shared::enums::DataType;

/// Evaluates a built-in function on already-evaluated argument values against injected ports.
pub(crate) fn evaluate_builtin_values(
    func: RuntimeBuiltin,
    args: Vec<Value>,
    output: &mut dyn OutputWriter,
    input: &mut dyn InputReader,
    fs: &mut dyn FileSystem,
    env: &dyn EnvProvider,
) -> Result<Option<Value>, RuntimeError> {
    let result = match func {
        RuntimeBuiltin::Inputf => {
            if let Some(prompt) = args.first() {
                output.write(&prompt.to_string())?;
            }
            Value::Str(input.read_line()?)
        }
        RuntimeBuiltin::Typef => Value::Type(args[0].data_type()),
        RuntimeBuiltin::Intf => match args.first() {
            None => Value::Int(0),
            Some(Value::Int(n)) => Value::Int(*n),
            Some(Value::Float(f)) => Value::Int(float_to_int(*f)?),
            Some(Value::Str(s)) => s.trim().parse::<i64>().map(Value::Int).map_err(|_| {
                RuntimeError::ValueError(format!("invalid literal for intf(): '{}'", s))
            })?,
            Some(other) => {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "intf",
                    expected: "str, int, or float",
                    actual: other.data_type(),
                });
            }
        },
        RuntimeBuiltin::Floatf => match args.first() {
            None => Value::Float(0.0),
            Some(Value::Float(f)) => Value::Float(*f),
            Some(Value::Int(n)) => Value::Float(*n as f64),
            Some(Value::Str(s)) => s.trim().parse::<f64>().map(Value::Float).map_err(|_| {
                RuntimeError::ValueError(format!("could not convert string to float: '{}'", s))
            })?,
            Some(other) => {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "floatf",
                    expected: "str, int, or float",
                    actual: other.data_type(),
                });
            }
        },
        RuntimeBuiltin::Strf => {
            Value::Str(args.first().map(ToString::to_string).unwrap_or_default())
        }
        RuntimeBuiltin::Boolf => Value::Bool(args.first().is_some_and(Value::is_truthy)),
        RuntimeBuiltin::Absf => match &args[0] {
            Value::Int(n) => Value::Int(n.checked_abs().ok_or_else(|| {
                RuntimeError::ArithmeticOverflow("absf() overflow".to_string())
            })?),
            Value::Float(f) => Value::Float(f.abs()),
            other => {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "absf",
                    expected: "int or float",
                    actual: other.data_type(),
                });
            }
        },
        RuntimeBuiltin::Powf => {
            if let Some(mod_val) = args.get(2) {
                let base = expect_int("powf", &args[0])?;
                let exp = expect_int("powf", &args[1])?;
                let modulus = expect_int("powf", mod_val)?;
                Value::Int(mod_pow(base, exp, modulus)?)
            } else {
                evaluate_binary(RuntimeBinaryOp::Pow, args[0].clone(), args[1].clone())?
            }
        }
        RuntimeBuiltin::Minf => select_numeric_extremum("minf", &args, true)?,
        RuntimeBuiltin::Maxf => select_numeric_extremum("maxf", &args, false)?,
        RuntimeBuiltin::Lenf => match &args[0] {
            Value::Str(s) => Value::Int(s.chars().count() as i64),
            Value::List(list) => {
                Value::Int(list.items.lock().expect("list lock poisoned").len() as i64)
            }
            Value::Dict(dict) => {
                Value::Int(dict.inner.lock().expect("dict lock poisoned").order.len() as i64)
            }
            other => {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "lenf",
                    expected: "str, list, or dict",
                    actual: other.data_type(),
                });
            }
        },
        RuntimeBuiltin::Appendf => {
            let Value::List(list) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "appendf",
                    expected: "list",
                    actual: args[0].data_type(),
                });
            };
            let mut val = args[1].clone();
            if let Some(expected_elem) = &list.elem_type {
                val.apply_expected_type(expected_elem);
                if !val.matches_type(expected_elem) {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "appendf",
                        expected: "matching list element type",
                        actual: val.data_type(),
                    });
                }
            }
            list.items.lock().expect("list lock poisoned").push(val);
            return Ok(None);
        }
        RuntimeBuiltin::Popf => {
            let Value::List(list) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "popf",
                    expected: "list",
                    actual: args[0].data_type(),
                });
            };
            let mut guard = list.items.lock().expect("list lock poisoned");
            if guard.is_empty() {
                return Err(RuntimeError::IndexError("pop from empty list".to_string()));
            }
            let pos = if let Some(idx_val) = args.get(1) {
                let idx = expect_int("popf", idx_val)?;
                resolve_index(idx, guard.len(), "pop")?
            } else {
                guard.len() - 1
            };
            guard.remove(pos)
        }
        RuntimeBuiltin::Sortf => {
            let Value::List(list) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "sortf",
                    expected: "list",
                    actual: args[0].data_type(),
                });
            };
            let mut guard = list.items.lock().expect("list lock poisoned");
            guard.sort_by(value_sort_cmp);
            return Ok(None);
        }
        RuntimeBuiltin::Splitf => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "splitf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            let parts: Vec<Value> = if let Some(sep_val) = args.get(1) {
                let Value::Str(sep) = sep_val else {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "splitf",
                        expected: "str",
                        actual: sep_val.data_type(),
                    });
                };
                if sep.is_empty() {
                    return Err(RuntimeError::ValueError("empty separator".to_string()));
                }
                s.split(sep.as_str())
                    .map(|part| Value::Str(part.to_string()))
                    .collect()
            } else {
                s.split_whitespace()
                    .map(|part| Value::Str(part.to_string()))
                    .collect()
            };
            Value::List(ListData::new(Some(DataType::Str), parts))
        }
        RuntimeBuiltin::Joinf => {
            let Value::Str(sep) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "joinf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            let Value::List(list) = &args[1] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "joinf",
                    expected: "list[str]",
                    actual: args[1].data_type(),
                });
            };
            let guard = list.items.lock().expect("list lock poisoned");
            let mut strings = Vec::with_capacity(guard.len());
            for item in guard.iter() {
                let Value::Str(part) = item else {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "joinf",
                        expected: "list[str]",
                        actual: item.data_type(),
                    });
                };
                strings.push(part.as_str());
            }
            Value::Str(strings.join(sep.as_str()))
        }
        RuntimeBuiltin::Trimf => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "trimf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            Value::Str(s.trim().to_string())
        }
        RuntimeBuiltin::Keysf => {
            let Value::Dict(dict) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "keysf",
                    expected: "dict",
                    actual: args[0].data_type(),
                });
            };
            let keys = dict
                .inner
                .lock()
                .expect("dict lock poisoned")
                .order
                .iter()
                .map(|(k, _)| k.clone())
                .collect();
            Value::List(ListData::new(dict.key_type.clone(), keys))
        }
        RuntimeBuiltin::Valuesf => {
            let Value::Dict(dict) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "valuesf",
                    expected: "dict",
                    actual: args[0].data_type(),
                });
            };
            let values = dict
                .inner
                .lock()
                .expect("dict lock poisoned")
                .order
                .iter()
                .map(|(_, v)| v.clone())
                .collect();
            Value::List(ListData::new(dict.val_type.clone(), values))
        }
        RuntimeBuiltin::Getf => {
            let Value::Dict(dict) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "getf",
                    expected: "dict",
                    actual: args[0].data_type(),
                });
            };
            let Some(dk) = DictKey::from_value(&args[1]) else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "getf",
                    expected: "str, int, or bool key",
                    actual: args[1].data_type(),
                });
            };
            let guard = dict.inner.lock().expect("dict lock poisoned");
            guard.get(&dk).cloned().unwrap_or(Value::None)
        }
        RuntimeBuiltin::Unwrapf => match (&args[0], args.get(1)) {
            (Value::None, Some(default_val)) => default_val.clone(),
            (Value::None, None) => {
                return Err(RuntimeError::ValueError(
                    "called unwrapf() on None".to_string(),
                ));
            }
            (val, _) => val.clone(),
        },
        RuntimeBuiltin::Formatf => {
            let Value::Str(template) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "formatf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            let rendered_args: Vec<String> = args[1..].iter().map(ToString::to_string).collect();
            let formatted =
                crate::shared::formatting::render_format_template(template, &rendered_args)
                    .map_err(RuntimeError::ValueError)?;
            Value::Str(formatted)
        }
        RuntimeBuiltin::Replacef => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "replacef",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            let Value::Str(old) = &args[1] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "replacef",
                    expected: "str",
                    actual: args[1].data_type(),
                });
            };
            let Value::Str(new_val) = &args[2] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "replacef",
                    expected: "str",
                    actual: args[2].data_type(),
                });
            };
            Value::Str(s.replace(old.as_str(), new_val.as_str()))
        }
        RuntimeBuiltin::Upperf => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "upperf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            Value::Str(s.to_uppercase())
        }
        RuntimeBuiltin::Lowerf => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "lowerf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            Value::Str(s.to_lowercase())
        }
        RuntimeBuiltin::Argsf => {
            let items = env.args().into_iter().map(Value::Str).collect();
            Value::List(ListData::new(Some(DataType::Str), items))
        }
        RuntimeBuiltin::Envf => {
            let Value::Str(name) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "envf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            match env.get_var(name) {
                Some(v) => Value::Str(v),
                None => Value::None,
            }
        }
        RuntimeBuiltin::Existsf => {
            let Value::Str(path) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "existsf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            Value::Bool(fs.exists(path))
        }
        RuntimeBuiltin::Readf => {
            let Value::Str(path) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "readf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            Value::Str(fs.read_file(path)?)
        }
        RuntimeBuiltin::Writef => {
            let Value::Str(path) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "writef",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            let Value::Str(content) = &args[1] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "writef",
                    expected: "str",
                    actual: args[1].data_type(),
                });
            };
            fs.write_file(path, content)?;
            return Ok(None);
        }
        RuntimeBuiltin::Ok => Value::Result(ResultData::Ok {
            value: Box::new(args[0].clone()),
            ok_type: None,
            err_type: None,
        }),
        RuntimeBuiltin::Err => Value::Result(ResultData::Err {
            error: Box::new(args[0].clone()),
            ok_type: None,
            err_type: None,
        }),
        RuntimeBuiltin::IsOkf => {
            let Value::Result(res) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "is_okf",
                    expected: "Result[T, E]",
                    actual: args[0].data_type(),
                });
            };
            Value::Bool(matches!(res, ResultData::Ok { .. }))
        }
        RuntimeBuiltin::IsErrf => {
            let Value::Result(res) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "is_errf",
                    expected: "Result[T, E]",
                    actual: args[0].data_type(),
                });
            };
            Value::Bool(matches!(res, ResultData::Err { .. }))
        }
        RuntimeBuiltin::UnwrapOkf => {
            let Value::Result(res) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "unwrap_okf",
                    expected: "Result[T, E]",
                    actual: args[0].data_type(),
                });
            };
            match (res, args.get(1)) {
                (ResultData::Ok { value, .. }, _) => (**value).clone(),
                (ResultData::Err { .. }, Some(default_val)) => default_val.clone(),
                (ResultData::Err { error, .. }, None) => {
                    return Err(RuntimeError::ValueError(format!(
                        "called unwrap_okf() on Err({})",
                        error
                    )));
                }
            }
        }
        RuntimeBuiltin::UnwrapErrf => {
            let Value::Result(res) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "unwrap_errf",
                    expected: "Result[T, E]",
                    actual: args[0].data_type(),
                });
            };
            match res {
                ResultData::Err { error, .. } => (**error).clone(),
                ResultData::Ok { value, .. } => {
                    return Err(RuntimeError::ValueError(format!(
                        "called unwrap_errf() on Ok({})",
                        value
                    )));
                }
            }
        }
        RuntimeBuiltin::TryReadf => {
            let Value::Str(path) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "try_readf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            match fs.read_file(path) {
                Ok(content) => Value::Result(ResultData::Ok {
                    value: Box::new(Value::Str(content)),
                    ok_type: Some(DataType::Str),
                    err_type: Some(DataType::Str),
                }),
                Err(err) => {
                    let msg = match err {
                        RuntimeError::IoError(m) => m,
                        other => other.to_string(),
                    };
                    Value::Result(ResultData::Err {
                        error: Box::new(Value::Str(msg)),
                        ok_type: Some(DataType::Str),
                        err_type: Some(DataType::Str),
                    })
                }
            }
        }
        RuntimeBuiltin::TryIntf => {
            let Value::Str(s) = &args[0] else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "try_intf",
                    expected: "str",
                    actual: args[0].data_type(),
                });
            };
            match s.trim().parse::<i64>() {
                Ok(n) => Value::Result(ResultData::Ok {
                    value: Box::new(Value::Int(n)),
                    ok_type: Some(DataType::Int),
                    err_type: Some(DataType::Str),
                }),
                Err(_) => Value::Result(ResultData::Err {
                    error: Box::new(Value::Str(format!("Invalid int literal '{}'.", s))),
                    ok_type: Some(DataType::Int),
                    err_type: Some(DataType::Str),
                }),
            }
        }
    };

    Ok(Some(result))
}

pub(crate) fn evaluate_unary(op: RuntimeUnaryOp, value: Value) -> Result<Value, RuntimeError> {
    let op_symbol = match op {
        RuntimeUnaryOp::Plus => "+",
        RuntimeUnaryOp::Minus => "-",
        RuntimeUnaryOp::Not => "not",
    };

    match (op, value) {
        (RuntimeUnaryOp::Plus, Value::Int(n)) => Ok(Value::Int(n)),
        (RuntimeUnaryOp::Plus, Value::Float(f)) => Ok(Value::Float(f)),
        (RuntimeUnaryOp::Minus, Value::Int(n)) => n.checked_neg().map(Value::Int).ok_or_else(|| {
            RuntimeError::ArithmeticOverflow("integer negation overflow".to_string())
        }),
        (RuntimeUnaryOp::Minus, Value::Float(f)) => Ok(Value::Float(-f)),
        (RuntimeUnaryOp::Not, val) => Ok(Value::Bool(!val.is_truthy())),
        (_, other) => Err(RuntimeError::InvalidUnaryOperatorType {
            op: op_symbol,
            actual: other.data_type(),
        }),
    }
}

pub(crate) fn evaluate_binary(
    op: RuntimeBinaryOp,
    lhs: Value,
    rhs: Value,
) -> Result<Value, RuntimeError> {
    match (op, &lhs, &rhs) {
        (RuntimeBinaryOp::Add, Value::Str(a), Value::Str(b)) => {
            Ok(Value::Str(format!("{}{}", a, b)))
        }
        (RuntimeBinaryOp::Add, Value::List(a), Value::List(b)) => {
            let mut combined = a.items.lock().expect("list lock poisoned").clone();
            combined.extend(b.items.lock().expect("list lock poisoned").iter().cloned());
            let elem_type = a.elem_type.clone().or_else(|| b.elem_type.clone());
            Ok(Value::List(ListData::new(elem_type, combined)))
        }
        (RuntimeBinaryOp::Div, _, _) => {
            if let (Some(a), Some(b)) = (as_f64(&lhs), as_f64(&rhs)) {
                if b == 0.0 {
                    return Err(RuntimeError::DivisionByZero);
                }
                return Ok(Value::Float(a / b));
            }
            Err(RuntimeError::InvalidOperatorTypes {
                op: binary_op_symbol(op),
                left: lhs.data_type(),
                right: rhs.data_type(),
            })
        }
        (op, Value::Int(a), Value::Int(b)) => match op {
            RuntimeBinaryOp::Add => a.checked_add(*b).map(Value::Int).ok_or_else(|| {
                RuntimeError::ArithmeticOverflow("integer addition overflow".to_string())
            }),
            RuntimeBinaryOp::Sub => a.checked_sub(*b).map(Value::Int).ok_or_else(|| {
                RuntimeError::ArithmeticOverflow("integer subtraction overflow".to_string())
            }),
            RuntimeBinaryOp::Mul => a.checked_mul(*b).map(Value::Int).ok_or_else(|| {
                RuntimeError::ArithmeticOverflow("integer multiplication overflow".to_string())
            }),
            RuntimeBinaryOp::FloorDiv => floor_div(*a, *b).map(Value::Int),
            RuntimeBinaryOp::Mod => floor_mod(*a, *b).map(Value::Int),
            RuntimeBinaryOp::Pow => int_pow(*a, *b),
            RuntimeBinaryOp::Div | RuntimeBinaryOp::And | RuntimeBinaryOp::Or => {
                unreachable!("handled earlier")
            }
        },
        (op, _, _) => {
            if let (Some(a), Some(b)) = (as_f64(&lhs), as_f64(&rhs)) {
                return match op {
                    RuntimeBinaryOp::Add => Ok(Value::Float(a + b)),
                    RuntimeBinaryOp::Sub => Ok(Value::Float(a - b)),
                    RuntimeBinaryOp::Mul => Ok(Value::Float(a * b)),
                    RuntimeBinaryOp::FloorDiv => {
                        if b == 0.0 {
                            Err(RuntimeError::DivisionByZero)
                        } else {
                            Ok(Value::Float((a / b).floor()))
                        }
                    }
                    RuntimeBinaryOp::Mod => {
                        if b == 0.0 {
                            Err(RuntimeError::DivisionByZero)
                        } else {
                            let mut r = a % b;
                            if r != 0.0 && ((r < 0.0) != (b < 0.0)) {
                                r += b;
                            }
                            Ok(Value::Float(r))
                        }
                    }
                    RuntimeBinaryOp::Pow => float_pow(a, b).map(Value::Float),
                    RuntimeBinaryOp::Div | RuntimeBinaryOp::And | RuntimeBinaryOp::Or => {
                        unreachable!("handled earlier")
                    }
                };
            }

            Err(RuntimeError::InvalidOperatorTypes {
                op: binary_op_symbol(op),
                left: lhs.data_type(),
                right: rhs.data_type(),
            })
        }
    }
}

pub(crate) fn resolve_index(idx: i64, len: usize, kind: &str) -> Result<usize, RuntimeError> {
    let pos = if idx < 0 {
        len as i128 + i128::from(idx)
    } else {
        i128::from(idx)
    };
    if pos < 0 || pos >= len as i128 {
        Err(RuntimeError::IndexError(format!(
            "{} index out of range",
            kind
        )))
    } else {
        Ok(pos as usize)
    }
}

pub(crate) fn evaluate_index(target_val: Value, idx_val: Value) -> Result<Value, RuntimeError> {
    match target_val {
        Value::List(list) => {
            let idx = expect_int("index", &idx_val)?;
            let guard = list.items.lock().expect("list lock poisoned");
            let pos = resolve_index(idx, guard.len(), "list")?;
            Ok(guard[pos].clone())
        }
        Value::Dict(dict) => {
            let Some(dk) = DictKey::from_value(&idx_val) else {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "dict",
                    expected: "str, int, or bool key",
                    actual: idx_val.data_type(),
                });
            };
            let guard = dict.inner.lock().expect("dict lock poisoned");
            guard
                .get(&dk)
                .cloned()
                .ok_or_else(|| RuntimeError::KeyError(format!("{}", idx_val)))
        }
        Value::Str(s) => {
            let idx = expect_int("index", &idx_val)?;
            let count = s.chars().count();
            let pos = resolve_index(idx, count, "string")?;
            let ch = s.chars().nth(pos).expect("bounds checked");
            Ok(Value::Str(ch.to_string()))
        }
        other => Err(RuntimeError::InvalidArgumentType {
            func: "index",
            expected: "list, dict, or str",
            actual: other.data_type(),
        }),
    }
}

pub(crate) fn evaluate_slice(
    target_val: Value,
    start_val: Option<Value>,
    end_val: Option<Value>,
    step_val: Option<Value>,
) -> Result<Value, RuntimeError> {
    let start_i = match start_val {
        Some(v) => Some(expect_int("slice", &v)?),
        None => None,
    };
    let end_i = match end_val {
        Some(v) => Some(expect_int("slice", &v)?),
        None => None,
    };
    let step_i = match step_val {
        Some(v) => expect_int("slice", &v)?,
        None => 1,
    };
    match target_val {
        Value::List(list) => {
            let guard = list.items.lock().expect("list lock poisoned");
            let indices = compute_slice_indices(guard.len(), start_i, end_i, step_i)?;
            let sliced = indices.into_iter().map(|i| guard[i].clone()).collect();
            Ok(Value::List(ListData::new(list.elem_type.clone(), sliced)))
        }
        Value::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let indices = compute_slice_indices(chars.len(), start_i, end_i, step_i)?;
            let sliced: String = indices.into_iter().map(|i| chars[i]).collect();
            Ok(Value::Str(sliced))
        }
        other => Err(RuntimeError::InvalidArgumentType {
            func: "slice",
            expected: "list or str",
            actual: other.data_type(),
        }),
    }
}

pub(crate) fn builtin_name(func: RuntimeBuiltin) -> &'static str {
    match func {
        RuntimeBuiltin::Inputf => "inputf",
        RuntimeBuiltin::Typef => "typef",
        RuntimeBuiltin::Intf => "intf",
        RuntimeBuiltin::Floatf => "floatf",
        RuntimeBuiltin::Strf => "strf",
        RuntimeBuiltin::Boolf => "boolf",
        RuntimeBuiltin::Absf => "absf",
        RuntimeBuiltin::Powf => "powf",
        RuntimeBuiltin::Minf => "minf",
        RuntimeBuiltin::Maxf => "maxf",
        RuntimeBuiltin::Lenf => "lenf",
        RuntimeBuiltin::Appendf => "appendf",
        RuntimeBuiltin::Popf => "popf",
        RuntimeBuiltin::Sortf => "sortf",
        RuntimeBuiltin::Splitf => "splitf",
        RuntimeBuiltin::Joinf => "joinf",
        RuntimeBuiltin::Trimf => "trimf",
        RuntimeBuiltin::Keysf => "keysf",
        RuntimeBuiltin::Valuesf => "valuesf",
        RuntimeBuiltin::Getf => "getf",
        RuntimeBuiltin::Unwrapf => "unwrapf",
        RuntimeBuiltin::Formatf => "formatf",
        RuntimeBuiltin::Replacef => "replacef",
        RuntimeBuiltin::Upperf => "upperf",
        RuntimeBuiltin::Lowerf => "lowerf",
        RuntimeBuiltin::Argsf => "argsf",
        RuntimeBuiltin::Envf => "envf",
        RuntimeBuiltin::Existsf => "existsf",
        RuntimeBuiltin::Readf => "readf",
        RuntimeBuiltin::Writef => "writef",
        RuntimeBuiltin::Ok => "Ok",
        RuntimeBuiltin::Err => "Err",
        RuntimeBuiltin::IsOkf => "is_okf",
        RuntimeBuiltin::IsErrf => "is_errf",
        RuntimeBuiltin::UnwrapOkf => "unwrap_okf",
        RuntimeBuiltin::UnwrapErrf => "unwrap_errf",
        RuntimeBuiltin::TryReadf => "try_readf",
        RuntimeBuiltin::TryIntf => "try_intf",
    }
}

pub(crate) fn compute_slice_indices(
    len: usize,
    start: Option<i64>,
    end: Option<i64>,
    step: i64,
) -> Result<Vec<usize>, RuntimeError> {
    if step == 0 {
        return Err(RuntimeError::ValueError(
            "slice step cannot be zero".to_string(),
        ));
    }

    let n = len as i128;
    let step_i = i128::from(step);
    let mut indices = Vec::new();

    if step_i > 0 {
        let s = match start {
            Some(v) => {
                let mut x = i128::from(v);
                if x < 0 {
                    x += n;
                }
                x.clamp(0, n)
            }
            None => 0,
        };
        let e = match end {
            Some(v) => {
                let mut x = i128::from(v);
                if x < 0 {
                    x += n;
                }
                x.clamp(0, n)
            }
            None => n,
        };
        let mut i = s;
        while i < e {
            indices.push(i as usize);
            i += step_i;
        }
    } else {
        let s = match start {
            Some(v) => {
                let mut x = i128::from(v);
                if x < 0 {
                    x += n;
                }
                x.clamp(-1, n - 1)
            }
            None => n - 1,
        };
        let e = match end {
            Some(v) => {
                let mut x = i128::from(v);
                if x < 0 {
                    x += n;
                }
                x.clamp(-1, n - 1)
            }
            None => -1,
        };
        let mut i = s;
        while i > e {
            indices.push(i as usize);
            i += step_i;
        }
    }

    Ok(indices)
}

fn value_sort_cmp(a: &Value, b: &Value) -> Ordering {
    if let Some(ord) = numeric_cmp(a, b) {
        return ord;
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

fn as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Int(n) => Some(*n as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

fn float_to_int(f: f64) -> Result<i64, RuntimeError> {
    if f.is_nan() {
        return Err(RuntimeError::ValueError(
            "cannot convert float NaN to integer".to_string(),
        ));
    }
    if f.is_infinite() {
        return Err(RuntimeError::ArithmeticOverflow(
            "cannot convert float infinity to integer".to_string(),
        ));
    }
    let truncated = f.trunc();
    if truncated < (i64::MIN as f64) || truncated >= 9223372036854775808.0 {
        return Err(RuntimeError::ArithmeticOverflow(
            "float too large to convert to int".to_string(),
        ));
    }
    Ok(truncated as i64)
}

fn numeric_cmp(lhs: &Value, rhs: &Value) -> Option<Ordering> {
    match (lhs, rhs) {
        (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
        (Value::Float(a), Value::Float(b)) => a.partial_cmp(b),
        (Value::Int(a), Value::Float(b)) => (*a as f64).partial_cmp(b),
        (Value::Float(a), Value::Int(b)) => a.partial_cmp(&(*b as f64)),
        _ => None,
    }
}

pub(crate) fn compare_values(
    op: RuntimeCompareOp,
    lhs: &Value,
    rhs: &Value,
) -> Result<bool, RuntimeError> {
    if matches!(op, RuntimeCompareOp::In | RuntimeCompareOp::NotIn) {
        let contained = match (lhs, rhs) {
            (Value::Str(sub), Value::Str(haystack)) => haystack.contains(sub.as_str()),
            (needle, Value::List(list)) => {
                let guard = list.items.lock().expect("list lock poisoned");
                let mut found = false;
                for item in guard.iter() {
                    if compare_values(RuntimeCompareOp::Eq, needle, item)? {
                        found = true;
                        break;
                    }
                }
                found
            }
            (needle, Value::Dict(dict)) => DictKey::from_value(needle)
                .is_some_and(|dk| dict.inner.lock().expect("dict lock poisoned").get(&dk).is_some()),
            _ => {
                return Err(RuntimeError::InvalidOperatorTypes {
                    op: compare_op_symbol(op),
                    left: lhs.data_type(),
                    right: rhs.data_type(),
                });
            }
        };
        return Ok(if op == RuntimeCompareOp::In {
            contained
        } else {
            !contained
        });
    }

    match op {
        RuntimeCompareOp::Eq => {
            if let Some(ord) = numeric_cmp(lhs, rhs) {
                return Ok(ord == Ordering::Equal);
            }
            return Ok(lhs == rhs);
        }
        RuntimeCompareOp::Ne => {
            if let Some(ord) = numeric_cmp(lhs, rhs) {
                return Ok(ord != Ordering::Equal);
            }
            if matches!(lhs, Value::Float(_)) || matches!(rhs, Value::Float(_)) {
                return Ok(true);
            }
            return Ok(lhs != rhs);
        }
        _ => {}
    }

    if let Some(ord) = numeric_cmp(lhs, rhs) {
        return Ok(match op {
            RuntimeCompareOp::Lt => ord == Ordering::Less,
            RuntimeCompareOp::Le => ord != Ordering::Greater,
            RuntimeCompareOp::Gt => ord == Ordering::Greater,
            RuntimeCompareOp::Ge => ord != Ordering::Less,
            _ => unreachable!(),
        });
    }

    if matches!(lhs, Value::Float(f) if f.is_nan()) || matches!(rhs, Value::Float(f) if f.is_nan())
    {
        return Ok(false);
    }

    let ord = match (lhs, rhs) {
        (Value::Str(a), Value::Str(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        _ => {
            return Err(RuntimeError::InvalidOperatorTypes {
                op: compare_op_symbol(op),
                left: lhs.data_type(),
                right: rhs.data_type(),
            });
        }
    };

    Ok(match op {
        RuntimeCompareOp::Lt => ord == Ordering::Less,
        RuntimeCompareOp::Le => ord != Ordering::Greater,
        RuntimeCompareOp::Gt => ord == Ordering::Greater,
        RuntimeCompareOp::Ge => ord != Ordering::Less,
        _ => unreachable!(),
    })
}

fn compare_op_symbol(op: RuntimeCompareOp) -> &'static str {
    match op {
        RuntimeCompareOp::Eq => "==",
        RuntimeCompareOp::Ne => "!=",
        RuntimeCompareOp::Lt => "<",
        RuntimeCompareOp::Le => "<=",
        RuntimeCompareOp::Gt => ">",
        RuntimeCompareOp::Ge => ">=",
        RuntimeCompareOp::In => "in",
        RuntimeCompareOp::NotIn => "not in",
    }
}

fn binary_op_symbol(op: RuntimeBinaryOp) -> &'static str {
    match op {
        RuntimeBinaryOp::Add => "+",
        RuntimeBinaryOp::Sub => "-",
        RuntimeBinaryOp::Mul => "*",
        RuntimeBinaryOp::Div => "/",
        RuntimeBinaryOp::FloorDiv => "//",
        RuntimeBinaryOp::Mod => "%",
        RuntimeBinaryOp::Pow => "**",
        RuntimeBinaryOp::And => "and",
        RuntimeBinaryOp::Or => "or",
    }
}

pub(crate) fn expect_int(func: &'static str, value: &Value) -> Result<i64, RuntimeError> {
    match value {
        Value::Int(n) => Ok(*n),
        other => Err(RuntimeError::InvalidArgumentType {
            func,
            expected: "int",
            actual: other.data_type(),
        }),
    }
}

fn select_numeric_extremum(
    func: &'static str,
    args: &[Value],
    pick_min: bool,
) -> Result<Value, RuntimeError> {
    let mut best = args[0].clone();
    if as_f64(&best).is_none() {
        return Err(RuntimeError::InvalidArgumentType {
            func,
            expected: "int or float",
            actual: best.data_type(),
        });
    }

    for arg in &args[1..] {
        let Some(ord) = numeric_cmp(arg, &best) else {
            return Err(RuntimeError::InvalidArgumentType {
                func,
                expected: "int or float",
                actual: arg.data_type(),
            });
        };
        let replace = if pick_min {
            ord == Ordering::Less
        } else {
            ord == Ordering::Greater
        };
        if replace {
            best = arg.clone();
        }
    }

    Ok(best)
}

fn floor_div(a: i64, b: i64) -> Result<i64, RuntimeError> {
    if b == 0 {
        return Err(RuntimeError::DivisionByZero);
    }
    if a == i64::MIN && b == -1 {
        return Err(RuntimeError::ArithmeticOverflow(
            "integer division overflow".to_string(),
        ));
    }
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        Ok(q - 1)
    } else {
        Ok(q)
    }
}

fn floor_mod(a: i64, b: i64) -> Result<i64, RuntimeError> {
    if b == 0 {
        return Err(RuntimeError::DivisionByZero);
    }
    if a == i64::MIN && b == -1 {
        return Ok(0);
    }
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        Ok(r + b)
    } else {
        Ok(r)
    }
}

fn floor_mod_i128(a: i128, b: i128) -> i128 {
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    }
}

fn int_pow(base: i64, exp: i64) -> Result<Value, RuntimeError> {
    if exp < 0 {
        if base == 0 {
            return Err(RuntimeError::DivisionByZero);
        }
        return Ok(Value::Float((base as f64).powf(exp as f64)));
    }

    if exp == 0 || base == 1 {
        return Ok(Value::Int(1));
    }
    if base == 0 {
        return Ok(Value::Int(0));
    }
    if base == -1 {
        return Ok(Value::Int(if exp % 2 == 0 { 1 } else { -1 }));
    }

    let exp_u32 = u32::try_from(exp)
        .map_err(|_| RuntimeError::ArithmeticOverflow("integer power overflow".to_string()))?;

    base.checked_pow(exp_u32)
        .map(Value::Int)
        .ok_or_else(|| RuntimeError::ArithmeticOverflow("integer power overflow".to_string()))
}

fn float_pow(base: f64, exp: f64) -> Result<f64, RuntimeError> {
    if base == 0.0 && exp < 0.0 {
        return Err(RuntimeError::DivisionByZero);
    }
    if base < 0.0 && exp.fract() != 0.0 {
        return Err(RuntimeError::ValueError(
            "cannot raise negative number to fractional power".to_string(),
        ));
    }
    Ok(base.powf(exp))
}

fn mod_pow(base: i64, exp: i64, modulus: i64) -> Result<i64, RuntimeError> {
    if modulus == 0 {
        return Err(RuntimeError::ValueError(
            "powf() 3rd argument cannot be 0".to_string(),
        ));
    }
    if exp < 0 {
        return Err(RuntimeError::ValueError(
            "negative exponent with modulus is not supported in powf()".to_string(),
        ));
    }

    let m = i128::from(modulus);
    let mut result = floor_mod_i128(1, m);
    let mut b = floor_mod_i128(i128::from(base), m);
    let mut e = exp as u64;

    while e > 0 {
        if e & 1 == 1 {
            result = floor_mod_i128(result * b, m);
        }
        e >>= 1;
        if e > 0 {
            b = floor_mod_i128(b * b, m);
        }
    }

    Ok(result as i64)
}
