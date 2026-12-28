use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::runtime::domain::entities::instruction::{
    EvalExpr, Instruction, RuntimeBinaryOp, RuntimeBuiltin, RuntimeCompareOp, RuntimeContracts,
    RuntimeEnumVariant, RuntimeMatchArm, RuntimeMatchPattern, RuntimeParam, RuntimeUnaryOp,
};
use crate::runtime::domain::entities::variable::{
    DictData, DictKey, EnumData, ListData, ResultData, StructData, Value, VariableRecord,
};
use crate::runtime::domain::enums::ExecutionStatus;
use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::helpers::dtos::{ExecuteProgramRequest, ExecutionReport};
use crate::runtime::ports::env_provider::EnvProvider;
use crate::runtime::ports::file_system::FileSystem;
use crate::runtime::ports::input_reader::InputReader;
use crate::runtime::ports::output_writer::OutputWriter;
use crate::runtime::ports::symbol_repository::SymbolRepository;
use crate::shared::enums::DataType;

const MAX_RECURSION_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq)]
enum StepOutcome {
    Next,
    Break,
    Continue,
    Return(Option<Value>),
}

#[derive(Debug, Clone)]
struct FunctionRecord {
    params: Vec<(String, DataType)>,
    return_type: Option<DataType>,
    contracts: RuntimeContracts,
    body: Vec<Instruction>,
}

#[derive(Debug, Clone)]
struct StructRecord {
    fields: Vec<(String, DataType)>,
    invariants: Vec<EvalExpr>,
    methods: HashMap<String, Arc<FunctionRecord>>,
}

#[derive(Debug, Clone)]
struct EnumRecord {
    variants: HashMap<String, Vec<DataType>>,
}

/// Application service executing runtime instructions against injected ports.
pub struct ExecutionService {
    symbols: Box<dyn SymbolRepository>,
    output: Box<dyn OutputWriter>,
    input: Box<dyn InputReader>,
    fs: Box<dyn FileSystem>,
    env: Box<dyn EnvProvider>,
    functions: HashMap<String, Arc<FunctionRecord>>,
    structs: HashMap<String, Arc<StructRecord>>,
    struct_names: HashSet<String>,
    enums: HashMap<String, Arc<EnumRecord>>,
    enum_names: HashSet<String>,
    call_depth: usize,
}

impl ExecutionService {
    pub fn new(
        symbols: Box<dyn SymbolRepository>,
        output: Box<dyn OutputWriter>,
        input: Box<dyn InputReader>,
        fs: Box<dyn FileSystem>,
        env: Box<dyn EnvProvider>,
    ) -> Self {
        Self {
            symbols,
            output,
            input,
            fs,
            env,
            functions: HashMap::new(),
            structs: HashMap::new(),
            struct_names: HashSet::new(),
            enums: HashMap::new(),
            enum_names: HashSet::new(),
            call_depth: 0,
        }
    }

    fn parse_runtime_type(&self, var_name: &str, raw: &str) -> Result<DataType, RuntimeError> {
        DataType::from_str_with_user_types(raw, &self.struct_names, &self.enum_names).map_err(|_| {
            RuntimeError::UnsupportedType {
                name: var_name.to_string(),
                var_type: raw.to_string(),
            }
        })
    }

    /// Executes all instructions sequentially, stopping on the first runtime error.
    pub fn execute_program(
        &mut self,
        request: ExecuteProgramRequest,
    ) -> Result<ExecutionReport, RuntimeError> {
        self.execute_program_with_mode(request, false)
    }

    /// Executes REPL instructions, printing non-void top-level expression values.
    pub fn execute_program_repl(
        &mut self,
        request: ExecuteProgramRequest,
    ) -> Result<ExecutionReport, RuntimeError> {
        self.execute_program_with_mode(request, true)
    }

    fn execute_program_with_mode(
        &mut self,
        request: ExecuteProgramRequest,
        print_top_level_exprs: bool,
    ) -> Result<ExecutionReport, RuntimeError> {
        let mut executed = 0;

        for instruction in &request.instructions {
            if print_top_level_exprs {
                if let Instruction::Evaluate(expr) = instruction {
                    match expr {
                        EvalExpr::FunctionCall { name, args } => {
                            if let Some(val) = self.call_user_function(name, args)? {
                                self.output.write_line(&val.to_string())?;
                            }
                        }
                        EvalExpr::MethodCall {
                            object,
                            method,
                            args,
                        } => {
                            if let Some(val) = self.call_struct_method(object, method, args)? {
                                self.output.write_line(&val.to_string())?;
                            }
                        }
                        EvalExpr::BuiltinCall {
                            func:
                                func @ (RuntimeBuiltin::Appendf
                                | RuntimeBuiltin::Sortf
                                | RuntimeBuiltin::Writef),
                            args,
                        } => {
                            self.evaluate_builtin(*func, args)?;
                        }
                        other => {
                            let val = self.evaluate(other)?;
                            self.output.write_line(&val.to_string())?;
                        }
                    }
                    executed += 1;
                    continue;
                }
            }
            self.execute_step(instruction, false)?;
            executed += 1;
        }

        Ok(ExecutionReport {
            status: ExecutionStatus::Completed,
            executed_instructions: executed,
        })
    }

    /// Executes a single top-level instruction.
    pub fn execute_instruction(&mut self, instruction: Instruction) -> Result<(), RuntimeError> {
        self.execute_step(&instruction, false)?;
        Ok(())
    }

    /// Invokes a zero-argument user-defined function by name (used by `mofo test`).
    pub fn invoke_function(&mut self, name: &str) -> Result<(), RuntimeError> {
        self.call_user_function(name, &[])?;
        Ok(())
    }

    fn execute_block(
        &mut self,
        instructions: &[Instruction],
        in_loop: bool,
    ) -> Result<StepOutcome, RuntimeError> {
        for instruction in instructions {
            let outcome = self.execute_step(instruction, in_loop)?;
            if outcome != StepOutcome::Next {
                return Ok(outcome);
            }
        }
        Ok(StepOutcome::Next)
    }

    fn execute_step(
        &mut self,
        instruction: &Instruction,
        in_loop: bool,
    ) -> Result<StepOutcome, RuntimeError> {
        match instruction {
            Instruction::Print(expr) => {
                let value = self.evaluate(expr)?;
                self.output.write_line(&value.to_string())?;
                Ok(StepOutcome::Next)
            }
            Instruction::Assert { condition, message } => {
                if !self.evaluate(condition)?.is_truthy() {
                    let msg = match message {
                        Some(msg_expr) => self.evaluate(msg_expr)?.to_string(),
                        None => "assertion failed".to_string(),
                    };
                    return Err(RuntimeError::AssertionError(msg));
                }
                Ok(StepOutcome::Next)
            }
            Instruction::Evaluate(EvalExpr::FunctionCall { name, args }) => {
                self.call_user_function(name, args)?;
                Ok(StepOutcome::Next)
            }
            Instruction::Evaluate(EvalExpr::MethodCall {
                object,
                method,
                args,
            }) => {
                self.call_struct_method(object, method, args)?;
                Ok(StepOutcome::Next)
            }
            Instruction::Evaluate(EvalExpr::BuiltinCall {
                func:
                    func @ (RuntimeBuiltin::Appendf
                    | RuntimeBuiltin::Sortf
                    | RuntimeBuiltin::Writef),
                args,
            }) => {
                self.evaluate_builtin(*func, args)?;
                Ok(StepOutcome::Next)
            }
            Instruction::Evaluate(expr) => {
                self.evaluate(expr)?;
                Ok(StepOutcome::Next)
            }
            Instruction::Assign {
                name,
                var_type,
                value,
            } => {
                let expected_type = self.parse_runtime_type(name, var_type)?;
                let mut resolved_value = self.evaluate(value)?;
                resolved_value.apply_expected_type(&expected_type);

                if !resolved_value.matches_type(&expected_type) {
                    return Err(RuntimeError::TypeMismatch {
                        name: name.clone(),
                        expected: expected_type,
                        actual: resolved_value.data_type(),
                    });
                }

                self.symbols.save(VariableRecord {
                    name: name.clone(),
                    data_type: expected_type,
                    value: resolved_value,
                });
                Ok(StepOutcome::Next)
            }
            Instruction::Reassign { name, op, value } => {
                let existing = self
                    .symbols
                    .get(name)
                    .cloned()
                    .ok_or_else(|| RuntimeError::UndefinedVariable(name.clone()))?;

                let rhs = self.evaluate(value)?;
                let mut new_value = match op {
                    None => rhs,
                    Some(bin_op) => evaluate_binary(*bin_op, existing.value, rhs)?,
                };
                new_value.apply_expected_type(&existing.data_type);

                if !new_value.matches_type(&existing.data_type) {
                    return Err(RuntimeError::TypeMismatch {
                        name: name.clone(),
                        expected: existing.data_type,
                        actual: new_value.data_type(),
                    });
                }

                if !self.symbols.update_existing(VariableRecord {
                    name: name.clone(),
                    data_type: existing.data_type,
                    value: new_value,
                }) {
                    return Err(RuntimeError::UndefinedVariable(name.clone()));
                }
                Ok(StepOutcome::Next)
            }
            Instruction::IndexReassign {
                target,
                index,
                op,
                value,
            } => {
                let target_val = self.evaluate(target)?;
                match target_val {
                    Value::List(list) => {
                        let idx_val = self.evaluate(index)?;
                        let idx = expect_int("index", &idx_val)?;
                        let rhs = self.evaluate(value)?;

                        let mut guard = list.items.lock().expect("list lock poisoned");
                        let pos = resolve_index(idx, guard.len(), "list")?;
                        let current_elem = guard[pos].clone();
                        let mut new_elem = match op {
                            None => rhs,
                            Some(bin_op) => evaluate_binary(*bin_op, current_elem, rhs)?,
                        };

                        if let Some(expected_elem) = &list.elem_type {
                            new_elem.apply_expected_type(expected_elem);
                            if !new_elem.matches_type(expected_elem) {
                                return Err(RuntimeError::TypeMismatch {
                                    name: "list element".to_string(),
                                    expected: expected_elem.clone(),
                                    actual: new_elem.data_type(),
                                });
                            }
                        }
                        guard[pos] = new_elem;
                        Ok(StepOutcome::Next)
                    }
                    Value::Dict(dict) => {
                        let key_val = self.evaluate(index)?;
                        let Some(dk) = DictKey::from_value(&key_val) else {
                            return Err(RuntimeError::InvalidArgumentType {
                                func: "dict index",
                                expected: "str, int, or bool",
                                actual: key_val.data_type(),
                            });
                        };
                        if let Some(expected_k) = &dict.key_type {
                            if key_val.data_type() != *expected_k {
                                return Err(RuntimeError::TypeMismatch {
                                    name: "dict key".to_string(),
                                    expected: expected_k.clone(),
                                    actual: key_val.data_type(),
                                });
                            }
                        }
                        let rhs = self.evaluate(value)?;

                        let mut guard = dict.inner.lock().expect("dict lock poisoned");
                        let mut new_val = match op {
                            None => rhs,
                            Some(bin_op) => {
                                let existing = guard
                                    .get(&dk)
                                    .cloned()
                                    .ok_or_else(|| RuntimeError::KeyError(format!("{}", key_val)))?;
                                evaluate_binary(*bin_op, existing, rhs)?
                            }
                        };
                        if let Some(expected_v) = &dict.val_type {
                            new_val.apply_expected_type(expected_v);
                            if !new_val.matches_type(expected_v) {
                                return Err(RuntimeError::TypeMismatch {
                                    name: "dict value".to_string(),
                                    expected: expected_v.clone(),
                                    actual: new_val.data_type(),
                                });
                            }
                        }
                        guard.insert(key_val, dk, new_val);
                        Ok(StepOutcome::Next)
                    }
                    other => Err(RuntimeError::InvalidArgumentType {
                        func: "index assignment",
                        expected: "list or dict",
                        actual: other.data_type(),
                    }),
                }
            }
            Instruction::FieldReassign {
                target,
                field,
                op,
                value,
            } => self.execute_field_reassign(target, field, *op, value),
            Instruction::StructDef {
                name,
                fields,
                invariants,
                methods,
            } => self.register_struct(name, fields, invariants, methods),
            Instruction::EnumDef { name, variants } => self.register_enum(name, variants),
            Instruction::Match { subject, arms } => self.execute_match(subject, arms, in_loop),
            Instruction::If {
                branches,
                else_body,
            } => {
                for (condition, body) in branches {
                    if self.evaluate(condition)?.is_truthy() {
                        return self.execute_block(body, in_loop);
                    }
                }
                if let Some(body) = else_body {
                    return self.execute_block(body, in_loop);
                }
                Ok(StepOutcome::Next)
            }
            Instruction::While { condition, body } => {
                while self.evaluate(condition)?.is_truthy() {
                    match self.execute_block(body, true)? {
                        StepOutcome::Break => break,
                        StepOutcome::Continue | StepOutcome::Next => {}
                        ret @ StepOutcome::Return(_) => return Ok(ret),
                    }
                }
                Ok(StepOutcome::Next)
            }
            Instruction::ForRange {
                var_name,
                args,
                body,
            } => self.execute_for_range(var_name, args, body),
            Instruction::ForEach {
                var_name,
                iterable,
                body,
            } => self.execute_for_each(var_name, iterable, body),
            Instruction::FunctionDef {
                name,
                params,
                return_type,
                contracts,
                body,
            } => self.register_function(name, params, return_type.as_deref(), contracts, body),
            Instruction::Return(expr) => {
                let value = match expr {
                    Some(e) => Some(self.evaluate(e)?),
                    None => None,
                };
                Ok(StepOutcome::Return(value))
            }
            Instruction::Break => {
                if !in_loop {
                    return Err(RuntimeError::ControlFlow(
                        "'break' outside loop".to_string(),
                    ));
                }
                Ok(StepOutcome::Break)
            }
            Instruction::Continue => {
                if !in_loop {
                    return Err(RuntimeError::ControlFlow(
                        "'continue' outside loop".to_string(),
                    ));
                }
                Ok(StepOutcome::Continue)
            }
            Instruction::Pass => Ok(StepOutcome::Next),
        }
    }

    fn execute_for_range(
        &mut self,
        var_name: &str,
        arg_exprs: &[EvalExpr],
        body: &[Instruction],
    ) -> Result<StepOutcome, RuntimeError> {
        let mut vals = Vec::with_capacity(arg_exprs.len());
        for expr in arg_exprs {
            let val = self.evaluate(expr)?;
            vals.push(expect_int("rangef", &val)?);
        }

        let (start, stop, step) = match vals.as_slice() {
            [stop] => (0_i128, i128::from(*stop), 1_i128),
            [start, stop] => (i128::from(*start), i128::from(*stop), 1_i128),
            [start, stop, step] => (i128::from(*start), i128::from(*stop), i128::from(*step)),
            _ => {
                return Err(RuntimeError::ValueError(format!(
                    "rangef() expected 1 to 3 arguments, got {}",
                    vals.len()
                )));
            }
        };

        if step == 0 {
            return Err(RuntimeError::ValueError(
                "rangef() arg 3 must not be zero".to_string(),
            ));
        }

        if let Some(existing) = self.symbols.get(var_name) {
            if existing.data_type != DataType::Int {
                return Err(RuntimeError::TypeMismatch {
                    name: var_name.to_string(),
                    expected: existing.data_type.clone(),
                    actual: DataType::Int,
                });
            }
        }

        let mut current = start;
        while (step > 0 && current < stop) || (step < 0 && current > stop) {
            self.symbols.save(VariableRecord {
                name: var_name.to_string(),
                data_type: DataType::Int,
                value: Value::Int(current as i64),
            });

            match self.execute_block(body, true)? {
                StepOutcome::Break => break,
                StepOutcome::Continue | StepOutcome::Next => {}
                ret @ StepOutcome::Return(_) => return Ok(ret),
            }
            current += step;
        }

        Ok(StepOutcome::Next)
    }

    fn execute_for_each(
        &mut self,
        var_name: &str,
        iterable: &EvalExpr,
        body: &[Instruction],
    ) -> Result<StepOutcome, RuntimeError> {
        let iter_val = self.evaluate(iterable)?;
        let (items, elem_type) = match iter_val {
            Value::List(list) => {
                let items = list.items.lock().expect("list lock poisoned").clone();
                let elem_dt = list
                    .elem_type
                    .or_else(|| items.first().map(Value::data_type))
                    .unwrap_or(DataType::Type);
                (items, elem_dt)
            }
            Value::Dict(dict) => {
                let keys: Vec<Value> = dict
                    .inner
                    .lock()
                    .expect("dict lock poisoned")
                    .order
                    .iter()
                    .map(|(k, _)| k.clone())
                    .collect();
                let key_dt = dict
                    .key_type
                    .or_else(|| keys.first().map(Value::data_type))
                    .unwrap_or(DataType::Str);
                (keys, key_dt)
            }
            Value::Str(s) => (
                s.chars().map(|c| Value::Str(c.to_string())).collect(),
                DataType::Str,
            ),
            other => {
                return Err(RuntimeError::InvalidArgumentType {
                    func: "for",
                    expected: "list, dict, or str",
                    actual: other.data_type(),
                });
            }
        };

        if let Some(existing) = self.symbols.get(var_name) {
            if existing.data_type != elem_type && !items.is_empty() {
                return Err(RuntimeError::TypeMismatch {
                    name: var_name.to_string(),
                    expected: existing.data_type.clone(),
                    actual: elem_type,
                });
            }
        }

        for item in items {
            self.symbols.save(VariableRecord {
                name: var_name.to_string(),
                data_type: item.data_type(),
                value: item,
            });
            match self.execute_block(body, true)? {
                StepOutcome::Break => break,
                StepOutcome::Continue | StepOutcome::Next => {}
                ret @ StepOutcome::Return(_) => return Ok(ret),
            }
        }

        Ok(StepOutcome::Next)
    }

    fn register_function(
        &mut self,
        name: &str,
        params: &[RuntimeParam],
        return_type: Option<&str>,
        contracts: &RuntimeContracts,
        body: &[Instruction],
    ) -> Result<StepOutcome, RuntimeError> {
        let mut parsed_params = Vec::with_capacity(params.len());
        for param in params {
            let dt = self.parse_runtime_type(&param.name, &param.var_type)?;
            parsed_params.push((param.name.clone(), dt));
        }

        let parsed_return = match return_type {
            Some(rt) => Some(self.parse_runtime_type(name, rt)?),
            None => None,
        };

        self.functions.insert(
            name.to_string(),
            Arc::new(FunctionRecord {
                params: parsed_params,
                return_type: parsed_return,
                contracts: contracts.clone(),
                body: body.to_vec(),
            }),
        );
        Ok(StepOutcome::Next)
    }

    #[inline(never)]
    fn execute_field_reassign(
        &mut self,
        target: &EvalExpr,
        field: &str,
        op: Option<RuntimeBinaryOp>,
        value: &EvalExpr,
    ) -> Result<StepOutcome, RuntimeError> {
        let target_val = self.evaluate(target)?;
        let Value::Struct(struct_data) = target_val else {
            return Err(RuntimeError::InvalidArgumentType {
                func: "field assignment",
                expected: "struct",
                actual: target_val.data_type(),
            });
        };
        let struct_rec = self
            .structs
            .get(&struct_data.struct_name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(struct_data.struct_name.clone()))?;
        let (_, field_dt) = struct_rec
            .fields
            .iter()
            .find(|(f_name, _)| f_name == field)
            .ok_or_else(|| RuntimeError::UndefinedVariable(field.to_string()))?;

        let rhs = self.evaluate(value)?;
        let (new_val, candidate_fields) = {
            let guard = struct_data.fields.lock().expect("struct lock poisoned");
            let Some((_, current)) = guard.iter().find(|(f_name, _)| f_name == field) else {
                return Err(RuntimeError::UndefinedVariable(field.to_string()));
            };
            let mut next_val = match op {
                None => rhs,
                Some(bin_op) => evaluate_binary(bin_op, current.clone(), rhs)?,
            };
            next_val.apply_expected_type(field_dt);
            if !next_val.matches_type(field_dt) {
                return Err(RuntimeError::TypeMismatch {
                    name: field.to_string(),
                    expected: field_dt.clone(),
                    actual: next_val.data_type(),
                });
            }
            let mut cand = guard.clone();
            for (f_name, f_val) in cand.iter_mut() {
                if f_name == field {
                    *f_val = next_val.clone();
                    break;
                }
            }
            (next_val, cand)
        };

        self.check_struct_invariants(
            &struct_data.struct_name,
            &struct_rec.invariants,
            &candidate_fields,
        )?;

        let mut guard = struct_data.fields.lock().expect("struct lock poisoned");
        for (f_name, f_val) in guard.iter_mut() {
            if f_name == field {
                *f_val = new_val;
                break;
            }
        }
        Ok(StepOutcome::Next)
    }

    #[inline(never)]
    fn register_struct(
        &mut self,
        name: &str,
        fields: &[RuntimeParam],
        invariants: &[EvalExpr],
        methods: &[crate::runtime::domain::entities::instruction::RuntimeStructMethod],
    ) -> Result<StepOutcome, RuntimeError> {
        self.struct_names.insert(name.to_string());
        let mut parsed_fields = Vec::with_capacity(fields.len());
        for f in fields {
            let dt = self.parse_runtime_type(&f.name, &f.var_type)?;
            parsed_fields.push((f.name.clone(), dt));
        }
        let mut parsed_methods = HashMap::new();
        for m in methods {
            let mut parsed_params = Vec::with_capacity(m.params.len());
            for param in &m.params {
                let dt = self.parse_runtime_type(&param.name, &param.var_type)?;
                parsed_params.push((param.name.clone(), dt));
            }
            let parsed_return = match m.return_type.as_deref() {
                Some(rt) => Some(self.parse_runtime_type(&m.name, rt)?),
                None => None,
            };
            parsed_methods.insert(
                m.name.clone(),
                Arc::new(FunctionRecord {
                    params: parsed_params,
                    return_type: parsed_return,
                    contracts: m.contracts.clone(),
                    body: m.body.clone(),
                }),
            );
        }
        self.structs.insert(
            name.to_string(),
            Arc::new(StructRecord {
                fields: parsed_fields,
                invariants: invariants.to_vec(),
                methods: parsed_methods,
            }),
        );
        Ok(StepOutcome::Next)
    }

    #[inline(never)]
    fn register_enum(
        &mut self,
        name: &str,
        variants: &[RuntimeEnumVariant],
    ) -> Result<StepOutcome, RuntimeError> {
        self.enum_names.insert(name.to_string());
        let mut parsed_variants = HashMap::new();
        for variant in variants {
            let mut payload = Vec::with_capacity(variant.payload_types.len());
            for pt in &variant.payload_types {
                payload.push(self.parse_runtime_type(&variant.name, pt)?);
            }
            parsed_variants.insert(variant.name.clone(), payload);
        }
        self.enums.insert(
            name.to_string(),
            Arc::new(EnumRecord {
                variants: parsed_variants,
            }),
        );
        Ok(StepOutcome::Next)
    }

    #[inline(never)]
    fn execute_match(
        &mut self,
        subject: &EvalExpr,
        arms: &[RuntimeMatchArm],
        in_loop: bool,
    ) -> Result<StepOutcome, RuntimeError> {
        let subj_val = self.evaluate(subject)?;
        for arm in arms {
            let matched_bindings: Option<Vec<(String, Value)>> = match (&arm.pattern, &subj_val) {
                (RuntimeMatchPattern::Wildcard, _) => Some(Vec::new()),
                (
                    RuntimeMatchPattern::EnumVariant {
                        enum_name,
                        variant,
                        bindings,
                    },
                    Value::Enum(e_data),
                ) if &e_data.enum_name == enum_name && &e_data.variant == variant => {
                    if bindings.len() != e_data.payload.len() {
                        return Err(RuntimeError::ArityMismatch {
                            name: format!("{}.{}", enum_name, variant),
                            expected: e_data.payload.len(),
                            actual: bindings.len(),
                        });
                    }
                    let mut out = Vec::new();
                    for (b_name, b_val) in bindings.iter().zip(e_data.payload.iter()) {
                        if b_name != "_" {
                            out.push((b_name.clone(), b_val.clone()));
                        }
                    }
                    Some(out)
                }
                (RuntimeMatchPattern::None, Value::None) => Some(Vec::new()),
                (RuntimeMatchPattern::Some { binding }, val) if !matches!(val, Value::None) => {
                    if binding == "_" {
                        Some(Vec::new())
                    } else {
                        Some(vec![(binding.clone(), val.clone())])
                    }
                }
                (
                    RuntimeMatchPattern::Ok { binding },
                    Value::Result(ResultData::Ok { value, .. }),
                ) => {
                    if binding == "_" {
                        Some(Vec::new())
                    } else {
                        Some(vec![(binding.clone(), (**value).clone())])
                    }
                }
                (
                    RuntimeMatchPattern::Err { binding },
                    Value::Result(ResultData::Err { error, .. }),
                ) => {
                    if binding == "_" {
                        Some(Vec::new())
                    } else {
                        Some(vec![(binding.clone(), (**error).clone())])
                    }
                }
                (RuntimeMatchPattern::BoolLiteral(b), Value::Bool(v)) if v == b => Some(Vec::new()),
                (RuntimeMatchPattern::IntLiteral(n), Value::Int(v)) if v == n => Some(Vec::new()),
                (RuntimeMatchPattern::StrLiteral(s), Value::Str(v)) if v == s => Some(Vec::new()),
                _ => None,
            };

            if let Some(bindings) = matched_bindings {
                if bindings.is_empty() {
                    return self.execute_block(&arm.body, in_loop);
                }
                self.symbols.push_scope();
                for (name, val) in bindings {
                    self.symbols.save(VariableRecord {
                        name,
                        data_type: val.data_type(),
                        value: val,
                    });
                }
                let res = self.execute_block(&arm.body, in_loop);
                self.symbols.pop_scope();
                return res;
            }
        }
        Err(RuntimeError::ValueError(format!(
            "Non-exhaustive match failure for value '{}'",
            subj_val
        )))
    }

    fn construct_enum(
        &mut self,
        enum_name: &str,
        variant: &str,
        arg_exprs: &[EvalExpr],
    ) -> Result<Value, RuntimeError> {
        let enum_rec = self
            .enums
            .get(enum_name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(enum_name.to_string()))?;
        let full_name = format!("{}.{}", enum_name, variant);
        let expected_payload = enum_rec
            .variants
            .get(variant)
            .ok_or_else(|| RuntimeError::UndefinedFunction(full_name.clone()))?;
        if arg_exprs.len() != expected_payload.len() {
            return Err(RuntimeError::ArityMismatch {
                name: full_name,
                expected: expected_payload.len(),
                actual: arg_exprs.len(),
            });
        }
        let mut payload = Vec::with_capacity(arg_exprs.len());
        for (idx, (expr, expected_dt)) in arg_exprs.iter().zip(expected_payload.iter()).enumerate() {
            let mut val = self.evaluate(expr)?;
            val.apply_expected_type(expected_dt);
            if !val.matches_type(expected_dt) {
                return Err(RuntimeError::TypeMismatch {
                    name: format!("{} arg {}", full_name, idx + 1),
                    expected: expected_dt.clone(),
                    actual: val.data_type(),
                });
            }
            payload.push(val);
        }
        Ok(Value::Enum(EnumData {
            enum_name: enum_name.to_string(),
            variant: variant.to_string(),
            payload,
        }))
    }

    fn call_user_function(
        &mut self,
        name: &str,
        arg_exprs: &[EvalExpr],
    ) -> Result<Option<Value>, RuntimeError> {
        let func = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(name.to_string()))?;
        self.invoke_record(name, &func, None, arg_exprs)
    }

    #[inline(never)]
    fn call_struct_method(
        &mut self,
        object: &EvalExpr,
        method: &str,
        arg_exprs: &[EvalExpr],
    ) -> Result<Option<Value>, RuntimeError> {
        let target_val = self.evaluate(object)?;
        let Value::Struct(struct_data) = target_val else {
            return Err(RuntimeError::InvalidArgumentType {
                func: "method call",
                expected: "struct",
                actual: target_val.data_type(),
            });
        };
        let struct_rec = self
            .structs
            .get(&struct_data.struct_name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(struct_data.struct_name.clone()))?;
        let full_name = format!("{}.{}", struct_data.struct_name, method);
        let method_rec = struct_rec
            .methods
            .get(method)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(full_name.clone()))?;
        let ret = self.invoke_record(&full_name, &method_rec, Some(&struct_data), arg_exprs)?;
        if !struct_rec.invariants.is_empty() {
            let current_fields = struct_data
                .fields
                .lock()
                .expect("struct lock poisoned")
                .clone();
            self.check_struct_invariants(
                &struct_data.struct_name,
                &struct_rec.invariants,
                &current_fields,
            )?;
        }
        Ok(ret)
    }

    fn invoke_record(
        &mut self,
        name: &str,
        func: &FunctionRecord,
        self_data: Option<&StructData>,
        arg_exprs: &[EvalExpr],
    ) -> Result<Option<Value>, RuntimeError> {
        if arg_exprs.len() != func.params.len() {
            return Err(RuntimeError::ArityMismatch {
                name: name.to_string(),
                expected: func.params.len(),
                actual: arg_exprs.len(),
            });
        }

        if self.call_depth >= MAX_RECURSION_DEPTH {
            return Err(RuntimeError::RecursionLimitExceeded);
        }

        let mut evaluated_args = Vec::with_capacity(arg_exprs.len());
        for (expr, (param_name, expected_type)) in arg_exprs.iter().zip(func.params.iter()) {
            let mut val = self.evaluate(expr)?;
            val.apply_expected_type(expected_type);
            if !val.matches_type(expected_type) {
                return Err(RuntimeError::TypeMismatch {
                    name: param_name.clone(),
                    expected: expected_type.clone(),
                    actual: val.data_type(),
                });
            }
            evaluated_args.push((param_name.clone(), expected_type.clone(), val));
        }

        self.call_depth += 1;
        self.symbols.push_scope();

        if let Some(struct_data) = self_data {
            self.symbols.save(VariableRecord {
                name: "self".to_string(),
                data_type: DataType::Struct(struct_data.struct_name.clone()),
                value: Value::Struct(struct_data.clone()),
            });
        }

        for (param_name, param_type, val) in evaluated_args {
            self.symbols.save(VariableRecord {
                name: param_name,
                data_type: param_type,
                value: val,
            });
        }

        let res = self.execute_callable_body(name, func);

        self.symbols.pop_scope();
        self.call_depth -= 1;

        res
    }

    fn execute_callable_body(
        &mut self,
        name: &str,
        func: &FunctionRecord,
    ) -> Result<Option<Value>, RuntimeError> {
        for (idx, req) in func.contracts.requires.iter().enumerate() {
            if !self.evaluate(req)?.is_truthy() {
                return Err(RuntimeError::PreconditionError {
                    name: name.to_string(),
                    clause_index: idx,
                });
            }
        }

        let step = self.execute_block(&func.body, false)?;
        let ret_val = match (func.return_type.clone(), step) {
            (Some(expected), StepOutcome::Return(Some(mut val))) => {
                val.apply_expected_type(&expected);
                if !val.matches_type(&expected) {
                    return Err(RuntimeError::ReturnTypeMismatch {
                        name: name.to_string(),
                        expected,
                        actual: val.data_type(),
                    });
                }
                self.symbols.save(VariableRecord {
                    name: "result".to_string(),
                    data_type: expected,
                    value: val.clone(),
                });
                Some(val)
            }
            (Some(expected), _) => {
                return Err(RuntimeError::MissingReturnValue {
                    name: name.to_string(),
                    expected,
                });
            }
            (None, StepOutcome::Return(Some(_))) => {
                return Err(RuntimeError::UnexpectedReturnValue {
                    name: name.to_string(),
                });
            }
            (None, _) => None,
        };

        for (idx, ens) in func.contracts.ensures.iter().enumerate() {
            if !self.evaluate(ens)?.is_truthy() {
                return Err(RuntimeError::PostconditionError {
                    name: name.to_string(),
                    clause_index: idx,
                });
            }
        }

        Ok(ret_val)
    }

    fn construct_struct(
        &mut self,
        name: &str,
        arg_exprs: &[EvalExpr],
    ) -> Result<Value, RuntimeError> {
        let struct_rec = self
            .structs
            .get(name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(name.to_string()))?;

        if arg_exprs.len() != struct_rec.fields.len() {
            return Err(RuntimeError::ArityMismatch {
                name: name.to_string(),
                expected: struct_rec.fields.len(),
                actual: arg_exprs.len(),
            });
        }

        let mut field_values = Vec::with_capacity(arg_exprs.len());
        for (expr, (field_name, expected_type)) in arg_exprs.iter().zip(struct_rec.fields.iter())
        {
            let mut val = self.evaluate(expr)?;
            val.apply_expected_type(expected_type);
            if !val.matches_type(expected_type) {
                return Err(RuntimeError::TypeMismatch {
                    name: field_name.clone(),
                    expected: expected_type.clone(),
                    actual: val.data_type(),
                });
            }
            field_values.push((field_name.clone(), val));
        }

        self.check_struct_invariants(name, &struct_rec.invariants, &field_values)?;
        Ok(Value::Struct(StructData::new(
            name.to_string(),
            field_values,
        )))
    }

    fn check_struct_invariants(
        &mut self,
        struct_name: &str,
        invariants: &[EvalExpr],
        field_values: &[(String, Value)],
    ) -> Result<(), RuntimeError> {
        if invariants.is_empty() {
            return Ok(());
        }
        self.symbols.push_scope();
        for (f_name, f_val) in field_values {
            self.symbols.save(VariableRecord {
                name: f_name.clone(),
                data_type: f_val.data_type(),
                value: f_val.clone(),
            });
        }
        let res = (|| -> Result<(), RuntimeError> {
            for (idx, inv) in invariants.iter().enumerate() {
                if !self.evaluate(inv)?.is_truthy() {
                    return Err(RuntimeError::PreconditionError {
                        name: struct_name.to_string(),
                        clause_index: idx,
                    });
                }
            }
            Ok(())
        })();
        self.symbols.pop_scope();
        res
    }

    fn evaluate(&mut self, expr: &EvalExpr) -> Result<Value, RuntimeError> {
        match expr {
            EvalExpr::Variable(name) => self
                .symbols
                .get(name)
                .map(|record| record.value.clone())
                .ok_or_else(|| RuntimeError::UndefinedVariable(name.clone())),
            EvalExpr::StringLiteral(value) => Ok(Value::Str(value.clone())),
            EvalExpr::IntLiteral(value) => Ok(Value::Int(*value)),
            EvalExpr::FloatLiteral(value) => Ok(Value::Float(*value)),
            EvalExpr::BoolLiteral(value) => Ok(Value::Bool(*value)),
            EvalExpr::NoneLiteral => Ok(Value::None),
            EvalExpr::ListLiteral(exprs) => {
                let mut items = Vec::with_capacity(exprs.len());
                for item_expr in exprs {
                    items.push(self.evaluate(item_expr)?);
                }
                let elem_type = items.first().map(Value::data_type);
                Ok(Value::List(ListData::new(elem_type, items)))
            }
            EvalExpr::DictLiteral(entries) => {
                let dict = DictData::new(None, None);
                let mut inferred_k = None;
                let mut inferred_v = None;
                {
                    let mut guard = dict.inner.lock().expect("dict lock poisoned");
                    for (k_expr, v_expr) in entries {
                        let k_val = self.evaluate(k_expr)?;
                        let Some(dk) = DictKey::from_value(&k_val) else {
                            return Err(RuntimeError::InvalidArgumentType {
                                func: "dict",
                                expected: "str, int, or bool key",
                                actual: k_val.data_type(),
                            });
                        };
                        let v_val = self.evaluate(v_expr)?;
                        if inferred_k.is_none() {
                            inferred_k = Some(k_val.data_type());
                            inferred_v = Some(v_val.data_type());
                        }
                        guard.insert(k_val, dk, v_val);
                    }
                }
                Ok(Value::Dict(DictData {
                    key_type: inferred_k,
                    val_type: inferred_v,
                    inner: dict.inner,
                }))
            }
            EvalExpr::Index { target, index } => {
                let target_val = self.evaluate(target)?;
                let idx_val = self.evaluate(index)?;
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
            EvalExpr::Slice {
                target,
                start,
                end,
                step,
            } => {
                let target_val = self.evaluate(target)?;
                let start_val = match start {
                    Some(e) => {
                        let v = self.evaluate(e)?;
                        Some(expect_int("slice", &v)?)
                    }
                    None => None,
                };
                let end_val = match end {
                    Some(e) => {
                        let v = self.evaluate(e)?;
                        Some(expect_int("slice", &v)?)
                    }
                    None => None,
                };
                let step_val = match step {
                    Some(e) => {
                        let v = self.evaluate(e)?;
                        expect_int("slice", &v)?
                    }
                    None => 1,
                };
                match target_val {
                    Value::List(list) => {
                        let guard = list.items.lock().expect("list lock poisoned");
                        let indices = compute_slice_indices(guard.len(), start_val, end_val, step_val)?;
                        let sliced = indices.into_iter().map(|i| guard[i].clone()).collect();
                        Ok(Value::List(ListData::new(list.elem_type.clone(), sliced)))
                    }
                    Value::Str(s) => {
                        let chars: Vec<char> = s.chars().collect();
                        let indices = compute_slice_indices(chars.len(), start_val, end_val, step_val)?;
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
            EvalExpr::Unary {
                op: RuntimeUnaryOp::Not,
                operand,
            } => {
                let val = self.evaluate(operand)?;
                Ok(Value::Bool(!val.is_truthy()))
            }
            EvalExpr::Unary { op, operand } => {
                let val = self.evaluate(operand)?;
                evaluate_unary(*op, val)
            }
            EvalExpr::Binary {
                op: RuntimeBinaryOp::And,
                left,
                right,
            } => {
                let lhs = self.evaluate(left)?;
                if !lhs.is_truthy() {
                    Ok(lhs)
                } else {
                    self.evaluate(right)
                }
            }
            EvalExpr::Binary {
                op: RuntimeBinaryOp::Or,
                left,
                right,
            } => {
                let lhs = self.evaluate(left)?;
                if lhs.is_truthy() {
                    Ok(lhs)
                } else {
                    self.evaluate(right)
                }
            }
            EvalExpr::Binary { op, left, right } => {
                let lhs = self.evaluate(left)?;
                let rhs = self.evaluate(right)?;
                evaluate_binary(*op, lhs, rhs)
            }
            EvalExpr::Comparison { left, comparisons } => {
                let mut current = self.evaluate(left)?;
                for (op, right_expr) in comparisons {
                    let next = self.evaluate(right_expr)?;
                    if !compare_values(*op, &current, &next)? {
                        return Ok(Value::Bool(false));
                    }
                    current = next;
                }
                Ok(Value::Bool(true))
            }
            EvalExpr::BuiltinCall { func, args } => self
                .evaluate_builtin(*func, args)?
                .ok_or_else(|| RuntimeError::VoidFunctionUsedAsValue {
                    name: builtin_name(*func).to_string(),
                }),
            EvalExpr::FunctionCall { name, args } => {
                if self.structs.contains_key(name) {
                    return self.construct_struct(name, args);
                }
                self.call_user_function(name, args)?
                    .ok_or_else(|| RuntimeError::VoidFunctionUsedAsValue { name: name.clone() })
            }
            EvalExpr::MemberAccess { object, member } => {
                if let EvalExpr::Variable(e_name) = object.as_ref() {
                    if self.symbols.get(e_name).is_none() && self.enums.contains_key(e_name) {
                        return self.construct_enum(e_name, member, &[]);
                    }
                }
                let target_val = self.evaluate(object)?;
                let Value::Struct(struct_data) = target_val else {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "field access",
                        expected: "struct",
                        actual: target_val.data_type(),
                    });
                };
                let guard = struct_data.fields.lock().expect("struct lock poisoned");
                guard
                    .iter()
                    .find(|(f_name, _)| f_name == member)
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| RuntimeError::UndefinedVariable(member.clone()))
            }
            EvalExpr::MethodCall {
                object,
                method,
                args,
            } => {
                if let EvalExpr::Variable(e_name) = object.as_ref() {
                    if self.symbols.get(e_name).is_none() && self.enums.contains_key(e_name) {
                        return self.construct_enum(e_name, method, args);
                    }
                }
                self.call_struct_method(object, method, args)?
                    .ok_or_else(|| RuntimeError::VoidFunctionUsedAsValue {
                        name: method.clone(),
                    })
            }
        }
    }

    fn evaluate_builtin(
        &mut self,
        func: RuntimeBuiltin,
        arg_exprs: &[EvalExpr],
    ) -> Result<Option<Value>, RuntimeError> {
        let mut args = Vec::with_capacity(arg_exprs.len());
        for expr in arg_exprs {
            args.push(self.evaluate(expr)?);
        }

        let result = match func {
            RuntimeBuiltin::Inputf => {
                if let Some(prompt) = args.first() {
                    self.output.write(&prompt.to_string())?;
                }
                Value::Str(self.input.read_line()?)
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
                Value::List(list) => Value::Int(list.items.lock().expect("list lock poisoned").len() as i64),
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
                let rendered_args: Vec<String> =
                    args[1..].iter().map(ToString::to_string).collect();
                let formatted = crate::shared::formatting::render_format_template(
                    template,
                    &rendered_args,
                )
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
                let items = self.env.args().into_iter().map(Value::Str).collect();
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
                match self.env.get_var(name) {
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
                Value::Bool(self.fs.exists(path))
            }
            RuntimeBuiltin::Readf => {
                let Value::Str(path) = &args[0] else {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "readf",
                        expected: "str",
                        actual: args[0].data_type(),
                    });
                };
                Value::Str(self.fs.read_file(path)?)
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
                self.fs.write_file(path, content)?;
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
                match self.fs.read_file(path) {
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
}

fn evaluate_unary(op: RuntimeUnaryOp, value: Value) -> Result<Value, RuntimeError> {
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
        (RuntimeUnaryOp::Not, _) => unreachable!("handled in evaluate()"),
        (_, other) => Err(RuntimeError::InvalidUnaryOperatorType {
            op: op_symbol,
            actual: other.data_type(),
        }),
    }
}

fn evaluate_binary(op: RuntimeBinaryOp, lhs: Value, rhs: Value) -> Result<Value, RuntimeError> {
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

fn resolve_index(idx: i64, len: usize, kind: &str) -> Result<usize, RuntimeError> {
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

fn builtin_name(func: RuntimeBuiltin) -> &'static str {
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

fn compute_slice_indices(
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

fn compare_values(op: RuntimeCompareOp, lhs: &Value, rhs: &Value) -> Result<bool, RuntimeError> {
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

fn expect_int(func: &'static str, value: &Value) -> Result<i64, RuntimeError> {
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
