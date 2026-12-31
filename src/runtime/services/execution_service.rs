use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::runtime::domain::entities::instruction::{
    EvalExpr, Instruction, RuntimeBinaryOp, RuntimeBuiltin, RuntimeContracts, RuntimeEnumVariant,
    RuntimeMatchArm, RuntimeMatchPattern, RuntimeParam,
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
use crate::runtime::services::bytecode_compiler::BytecodeCompiler;
use crate::runtime::services::value_ops::{
    builtin_name, compare_values, evaluate_binary, evaluate_builtin_values, evaluate_index,
    evaluate_slice, evaluate_unary, expect_int, resolve_index,
};
use crate::runtime::services::vm_service::{VmService, VmState};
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
    vm_state: VmState,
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
            vm_state: VmState::new(),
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

    /// Compiles and executes all instructions on the flat stack bytecode VM.
    pub fn execute_program(
        &mut self,
        request: ExecuteProgramRequest,
    ) -> Result<ExecutionReport, RuntimeError> {
        self.execute_program_vm(request, false)
    }

    /// Compiles and executes REPL instructions on the flat stack bytecode VM, printing non-void top-level expressions.
    pub fn execute_program_repl(
        &mut self,
        request: ExecuteProgramRequest,
    ) -> Result<ExecutionReport, RuntimeError> {
        self.execute_program_vm(request, true)
    }

    /// Executes instructions via the reference tree-walking interpreter (used for differential parity checks).
    pub fn execute_program_tree_walk(
        &mut self,
        request: ExecuteProgramRequest,
    ) -> Result<ExecutionReport, RuntimeError> {
        self.execute_program_with_mode(request, false)
    }

    fn execute_program_vm(
        &mut self,
        request: ExecuteProgramRequest,
        print_top_level_exprs: bool,
    ) -> Result<ExecutionReport, RuntimeError> {
        let entry_ip = BytecodeCompiler::compile_into(
            &mut self.vm_state.program,
            &request.instructions,
            print_top_level_exprs,
        )?;
        let mut vm = VmService::new(
            &mut self.vm_state,
            self.symbols.as_mut(),
            self.output.as_mut(),
            self.input.as_mut(),
            self.fs.as_mut(),
            self.env.as_ref(),
        );
        let _executed_opcodes = vm.run(entry_ip)?;
        Ok(ExecutionReport {
            status: ExecutionStatus::Completed,
            executed_instructions: request.instructions.len(),
        })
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

    /// Executes a single top-level instruction on the flat stack bytecode VM.
    pub fn execute_instruction(&mut self, instruction: Instruction) -> Result<(), RuntimeError> {
        self.execute_program_vm(
            ExecuteProgramRequest {
                instructions: vec![instruction],
            },
            false,
        )?;
        Ok(())
    }

    /// Invokes a zero-argument user-defined function by name on the VM (used by `mofo test`).
    pub fn invoke_function(&mut self, name: &str) -> Result<(), RuntimeError> {
        let mut vm = VmService::new(
            &mut self.vm_state,
            self.symbols.as_mut(),
            self.output.as_mut(),
            self.input.as_mut(),
            self.fs.as_mut(),
            self.env.as_ref(),
        );
        vm.invoke_function(name)?;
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
            Instruction::At(_, inner) => self.execute_step(inner, in_loop),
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
                ..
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
                self.symbols.push_block_scope();
                for (name, val) in bindings {
                    self.symbols.save(VariableRecord {
                        name,
                        data_type: val.data_type(),
                        value: val,
                    });
                }
                let res = self.execute_block(&arm.body, in_loop);
                self.symbols.pop_block_scope();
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
                evaluate_index(target_val, idx_val)
            }
            EvalExpr::Slice {
                target,
                start,
                end,
                step,
            } => {
                let target_val = self.evaluate(target)?;
                let start_val = match start {
                    Some(e) => Some(self.evaluate(e)?),
                    None => None,
                };
                let end_val = match end {
                    Some(e) => Some(self.evaluate(e)?),
                    None => None,
                };
                let step_val = match step {
                    Some(e) => Some(self.evaluate(e)?),
                    None => None,
                };
                evaluate_slice(target_val, start_val, end_val, step_val)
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
        evaluate_builtin_values(
            func,
            args,
            self.output.as_mut(),
            self.input.as_mut(),
            self.fs.as_mut(),
            self.env.as_ref(),
        )
    }
}
