use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::runtime::domain::entities::bytecode::{BytecodeProgram, CallMode, Constant, OpCode};
use crate::runtime::domain::entities::instruction::{RuntimeBinaryOp, RuntimeMatchPattern};
use crate::runtime::domain::entities::variable::{
    DictData, DictKey, EnumData, ListData, ResultData, StructData, Value, VariableRecord,
};
use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::ports::env_provider::EnvProvider;
use crate::runtime::ports::file_system::FileSystem;
use crate::runtime::ports::input_reader::InputReader;
use crate::runtime::ports::output_writer::OutputWriter;
use crate::runtime::ports::symbol_repository::SymbolRepository;
use crate::runtime::services::value_ops::{
    builtin_name, compare_values, evaluate_binary, evaluate_builtin_values, evaluate_index,
    evaluate_slice, evaluate_unary, expect_int, resolve_index,
};
use crate::shared::enums::DataType;
use crate::shared::errors::{SourceSpan, StackFrameInfo};

const MAX_RECURSION_DEPTH: usize = 64;
const RETURN_HALT: usize = usize::MAX;

#[derive(Debug, Clone)]
struct VmFunction {
    params: Vec<(String, DataType)>,
    return_type: Option<DataType>,
    entry_ip: usize,
    local_count: usize,
    result_slot: Option<usize>,
}

#[derive(Debug, Clone)]
struct VmStruct {
    fields: Vec<(String, DataType)>,
    invariant_entry_ip: Option<usize>,
    methods: HashMap<String, Arc<VmFunction>>,
}

#[derive(Debug, Clone)]
struct VmEnum {
    variants: HashMap<String, Vec<DataType>>,
}

enum LoopIter {
    Range {
        var_name: String,
        local_slot: Option<usize>,
        current: i128,
        stop: i128,
        step: i128,
    },
    Items {
        var_name: String,
        local_slot: Option<usize>,
        items: Vec<Value>,
        index: usize,
    },
}

enum PendingReceiver {
    Enum { enum_name: String, variant: String },
    Object(Value),
}

enum FrameKind {
    Function {
        name: String,
        return_type: Option<DataType>,
        result_slot: Option<usize>,
        mode: CallMode,
        pending_return: Option<Value>,
    },
    Method {
        name: String,
        struct_name: String,
        struct_data: StructData,
        return_type: Option<DataType>,
        result_slot: Option<usize>,
        mode: CallMode,
        pending_return: Option<Value>,
    },
    ConstructInvariant {
        struct_name: String,
        fields: Vec<(String, Value)>,
        mode: CallMode,
    },
    FieldInvariant {
        struct_name: String,
        struct_data: StructData,
        field_name: String,
        new_value: Value,
    },
    MethodInvariant {
        name: String,
        struct_name: String,
        mode: CallMode,
        pending_return: Option<Value>,
    },
}

struct CallFrame {
    return_ip: usize,
    iter_base: usize,
    scope_base: usize,
    locals_base: usize,
    kind: FrameKind,
}

/// Persistent runtime state for the flat stack bytecode VM (preserving REPL definitions).
pub struct VmState {
    pub program: BytecodeProgram,
    functions: HashMap<String, Arc<VmFunction>>,
    structs: HashMap<String, Arc<VmStruct>>,
    struct_names: HashSet<String>,
    enums: HashMap<String, Arc<VmEnum>>,
    enum_names: HashSet<String>,
}

impl Default for VmState {
    fn default() -> Self {
        Self::new()
    }
}

impl VmState {
    pub fn new() -> Self {
        Self {
            program: BytecodeProgram::new(),
            functions: HashMap::new(),
            structs: HashMap::new(),
            struct_names: HashSet::new(),
            enums: HashMap::new(),
            enum_names: HashSet::new(),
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
}

/// Flat stack bytecode virtual machine executing against injected runtime ports.
pub struct VmService<'a> {
    state: &'a mut VmState,
    symbols: &'a mut dyn SymbolRepository,
    output: &'a mut dyn OutputWriter,
    input: &'a mut dyn InputReader,
    fs: &'a mut dyn FileSystem,
    env: &'a dyn EnvProvider,
    stack: Vec<Value>,
    locals: Vec<Option<(DataType, Value)>>,
    pending_receivers: Vec<PendingReceiver>,
    iterators: Vec<LoopIter>,
    frames: Vec<CallFrame>,
    scope_depth: usize,
    call_depth: usize,
}

impl<'a> VmService<'a> {
    pub fn new(
        state: &'a mut VmState,
        symbols: &'a mut dyn SymbolRepository,
        output: &'a mut dyn OutputWriter,
        input: &'a mut dyn InputReader,
        fs: &'a mut dyn FileSystem,
        env: &'a dyn EnvProvider,
    ) -> Self {
        Self {
            state,
            symbols,
            output,
            input,
            fs,
            env,
            stack: Vec::new(),
            locals: Vec::new(),
            pending_receivers: Vec::new(),
            iterators: Vec::new(),
            frames: Vec::new(),
            scope_depth: 0,
            call_depth: 0,
        }
    }

    /// Executes flat bytecode starting at `entry_ip` until `OpCode::Halt` (returns executed op count).
    pub fn run(&mut self, entry_ip: usize) -> Result<usize, RuntimeError> {
        let mut last_ip = entry_ip;
        let result = self.dispatch_loop(entry_ip, &mut last_ip);
        match result {
            Ok(n) => Ok(n),
            Err(err) => {
                let traced = self.attach_trace(err, last_ip);
                self.unwind_all();
                Err(traced)
            }
        }
    }

    /// Invokes a zero-argument user-defined function by name inside the VM.
    pub fn invoke_function(&mut self, name: &str) -> Result<usize, RuntimeError> {
        let Some(func) = self.state.functions.get(name).cloned() else {
            return Err(RuntimeError::UndefinedFunction(name.to_string()));
        };
        if !func.params.is_empty() {
            return Err(RuntimeError::ArityMismatch {
                name: name.to_string(),
                expected: func.params.len(),
                actual: 0,
            });
        }
        if self.call_depth >= MAX_RECURSION_DEPTH {
            return Err(RuntimeError::RecursionLimitExceeded);
        }

        let scope_base = self.scope_depth;
        let iter_base = self.iterators.len();
        let locals_base = self.locals.len();
        self.locals.resize(locals_base + func.local_count, None);
        self.call_depth += 1;
        self.frames.push(CallFrame {
            return_ip: RETURN_HALT,
            iter_base,
            scope_base,
            locals_base,
            kind: FrameKind::Function {
                name: name.to_string(),
                return_type: func.return_type.clone(),
                result_slot: func.result_slot,
                mode: CallMode::Discard,
                pending_return: None,
            },
        });

        let mut last_ip = func.entry_ip;
        let result = self.dispatch_loop(func.entry_ip, &mut last_ip);
        match result {
            Ok(n) => Ok(n),
            Err(err) => {
                let traced = self.attach_trace(err, last_ip);
                self.unwind_all();
                Err(traced)
            }
        }
    }

    fn attach_trace(&self, err: RuntimeError, fault_ip: usize) -> RuntimeError {
        let fault_span = self.state.program.spans.get(fault_ip).copied().flatten();
        let traceback = self.build_traceback(fault_span);
        err.with_trace(fault_span, traceback)
    }

    fn build_traceback(&self, fault_span: Option<SourceSpan>) -> Vec<StackFrameInfo> {
        if self.frames.is_empty() {
            return Vec::new();
        }
        let mut trace = Vec::with_capacity(self.frames.len() + 1);
        for (idx, frame) in self.frames.iter().enumerate() {
            if frame.return_ip == RETURN_HALT {
                continue;
            }
            let caller_name = if idx == 0 {
                "<main>".to_string()
            } else {
                frame_label(&self.frames[idx - 1].kind).to_string()
            };
            let call_span = frame
                .return_ip
                .checked_sub(1)
                .and_then(|ip| self.state.program.spans.get(ip).copied().flatten());
            trace.push(StackFrameInfo {
                name: caller_name,
                line: call_span.map(|s| s.line),
                column: call_span.map(|s| s.column),
            });
        }
        let innermost = frame_label(&self.frames.last().expect("frames non-empty").kind);
        trace.push(StackFrameInfo {
            name: innermost.to_string(),
            line: fault_span.map(|s| s.line),
            column: fault_span.map(|s| s.column),
        });
        trace
    }

    fn push_scope(&mut self) {
        self.symbols.push_scope();
        self.scope_depth += 1;
    }

    fn push_block_scope(&mut self) {
        self.symbols.push_block_scope();
        self.scope_depth += 1;
    }

    fn pop_scope(&mut self) {
        if self.scope_depth > 0 {
            self.symbols.pop_scope();
            self.scope_depth -= 1;
        }
    }

    fn unwind_scopes_to(&mut self, target: usize) {
        while self.scope_depth > target {
            self.symbols.pop_scope();
            self.scope_depth -= 1;
        }
    }

    fn unwind_all(&mut self) {
        self.unwind_scopes_to(0);
        self.iterators.clear();
        self.stack.clear();
        self.locals.clear();
        self.pending_receivers.clear();
        self.frames.clear();
        self.call_depth = 0;
    }

    fn current_locals_base(&self) -> Result<usize, RuntimeError> {
        self.frames
            .last()
            .map(|f| f.locals_base)
            .ok_or_else(|| RuntimeError::ValueError("VM local access outside call frame".to_string()))
    }

    fn pop_value(&mut self) -> Result<Value, RuntimeError> {
        self.stack
            .pop()
            .ok_or_else(|| RuntimeError::ValueError("VM operand stack underflow".to_string()))
    }

    fn pop_args(&mut self, argc: usize) -> Result<Vec<Value>, RuntimeError> {
        if self.stack.len() < argc {
            return Err(RuntimeError::ValueError(
                "VM operand stack underflow reading arguments".to_string(),
            ));
        }
        let split = self.stack.len() - argc;
        Ok(self.stack.split_off(split))
    }

    fn deliver_return(
        &mut self,
        mode: CallMode,
        name: &str,
        value: Option<Value>,
    ) -> Result<(), RuntimeError> {
        match mode {
            CallMode::PushValue => {
                let v = value.ok_or_else(|| RuntimeError::VoidFunctionUsedAsValue {
                    name: name.to_string(),
                })?;
                self.stack.push(v);
            }
            CallMode::Discard => {}
            CallMode::PrintIfSome => {
                if let Some(v) = value {
                    self.output.write_line(&v.to_string())?;
                }
            }
        }
        Ok(())
    }

    fn current_callable_name(&self) -> &str {
        match self.frames.last().map(|f| &f.kind) {
            Some(FrameKind::Function { name, .. }) | Some(FrameKind::Method { name, .. }) => {
                name.as_str()
            }
            Some(FrameKind::ConstructInvariant { struct_name, .. })
            | Some(FrameKind::FieldInvariant { struct_name, .. })
            | Some(FrameKind::MethodInvariant { struct_name, .. }) => struct_name.as_str(),
            None => "<top-level>",
        }
    }

    fn dispatch_loop(
        &mut self,
        start_ip: usize,
        last_ip: &mut usize,
    ) -> Result<usize, RuntimeError> {
        let mut ip = start_ip;
        let mut executed = 0usize;

        loop {
            *last_ip = ip;
            let op = self.state.program.code[ip].clone();
            ip += 1;
            executed += 1;

            match op {
                OpCode::Halt => return Ok(executed),
                OpCode::Const(idx) => {
                    let val = match &self.state.program.constants[idx] {
                        Constant::Int(n) => Value::Int(*n),
                        Constant::Float(f) => Value::Float(*f),
                        Constant::Str(s) => Value::Str(s.clone()),
                        Constant::Bool(b) => Value::Bool(*b),
                        Constant::None => Value::None,
                    };
                    self.stack.push(val);
                }
                OpCode::Pop => {
                    self.pop_value()?;
                }
                OpCode::Print => {
                    let val = self.pop_value()?;
                    self.output.write_line(&val.to_string())?;
                }
                OpCode::LoadVar(name_idx) => {
                    let name = &self.state.program.names[name_idx];
                    let val = self
                        .symbols
                        .get(name)
                        .map(|r| r.value.clone())
                        .ok_or_else(|| RuntimeError::UndefinedVariable(name.clone()))?;
                    self.stack.push(val);
                }
                OpCode::DeclareVar { name_idx, type_idx } => {
                    let mut val = self.pop_value()?;
                    let name = self.state.program.names[name_idx].clone();
                    let raw_type = self.state.program.names[type_idx].clone();
                    let expected_type = self.state.parse_runtime_type(&name, &raw_type)?;
                    val.apply_expected_type(&expected_type);
                    if !val.matches_type(&expected_type) {
                        return Err(RuntimeError::TypeMismatch {
                            name,
                            expected: expected_type,
                            actual: val.data_type(),
                        });
                    }
                    self.symbols.save(VariableRecord {
                        name,
                        data_type: expected_type,
                        value: val,
                    });
                }
                OpCode::StoreExisting { name_idx } => {
                    let mut new_val = self.pop_value()?;
                    let name = self.state.program.names[name_idx].clone();
                    let existing = self
                        .symbols
                        .get(&name)
                        .cloned()
                        .ok_or_else(|| RuntimeError::UndefinedVariable(name.clone()))?;
                    new_val.apply_expected_type(&existing.data_type);
                    if !new_val.matches_type(&existing.data_type) {
                        return Err(RuntimeError::TypeMismatch {
                            name,
                            expected: existing.data_type,
                            actual: new_val.data_type(),
                        });
                    }
                    if !self.symbols.update_existing(VariableRecord {
                        name: name.clone(),
                        data_type: existing.data_type,
                        value: new_val,
                    }) {
                        return Err(RuntimeError::UndefinedVariable(name));
                    }
                }
                OpCode::LoadLocal { slot, name_idx } => {
                    let base = self.current_locals_base()?;
                    let val = self
                        .locals
                        .get(base + slot)
                        .and_then(|s| s.as_ref())
                        .map(|(_, v)| v.clone())
                        .ok_or_else(|| {
                            RuntimeError::UndefinedVariable(self.state.program.names[name_idx].clone())
                        })?;
                    self.stack.push(val);
                }
                OpCode::DeclareLocal {
                    slot,
                    name_idx,
                    type_idx,
                } => {
                    let base = self.current_locals_base()?;
                    let mut val = self.pop_value()?;
                    let name = self.state.program.names[name_idx].clone();
                    let raw_type = self.state.program.names[type_idx].clone();
                    let expected_type = self.state.parse_runtime_type(&name, &raw_type)?;
                    val.apply_expected_type(&expected_type);
                    if !val.matches_type(&expected_type) {
                        return Err(RuntimeError::TypeMismatch {
                            name,
                            expected: expected_type,
                            actual: val.data_type(),
                        });
                    }
                    self.locals[base + slot] = Some((expected_type, val));
                }
                OpCode::StoreLocal { slot, name_idx } => {
                    let base = self.current_locals_base()?;
                    let mut new_val = self.pop_value()?;
                    let expected_type = self
                        .locals
                        .get(base + slot)
                        .and_then(|s| s.as_ref())
                        .map(|(dt, _)| dt.clone())
                        .ok_or_else(|| {
                            RuntimeError::UndefinedVariable(self.state.program.names[name_idx].clone())
                        })?;
                    new_val.apply_expected_type(&expected_type);
                    if !new_val.matches_type(&expected_type) {
                        return Err(RuntimeError::TypeMismatch {
                            name: self.state.program.names[name_idx].clone(),
                            expected: expected_type,
                            actual: new_val.data_type(),
                        });
                    }
                    self.locals[base + slot] = Some((expected_type, new_val));
                }
                OpCode::PopScope => self.pop_scope(),
                OpCode::BuildList(count) => {
                    let items = self.pop_args(count)?;
                    let elem_type = items.first().map(Value::data_type);
                    self.stack.push(Value::List(ListData::new(elem_type, items)));
                }
                OpCode::BuildDict(pair_count) => {
                    let flat = self.pop_args(pair_count * 2)?;
                    let dict = DictData::new(None, None);
                    let mut inferred_k = None;
                    let mut inferred_v = None;
                    {
                        let mut guard = dict.inner.lock().expect("dict lock poisoned");
                        let mut iter = flat.into_iter();
                        while let (Some(k_val), Some(v_val)) = (iter.next(), iter.next()) {
                            let Some(dk) = DictKey::from_value(&k_val) else {
                                return Err(RuntimeError::InvalidArgumentType {
                                    func: "dict",
                                    expected: "str, int, or bool key",
                                    actual: k_val.data_type(),
                                });
                            };
                            if inferred_k.is_none() {
                                inferred_k = Some(k_val.data_type());
                                inferred_v = Some(v_val.data_type());
                            }
                            guard.insert(k_val, dk, v_val);
                        }
                    }
                    self.stack.push(Value::Dict(DictData {
                        key_type: inferred_k,
                        val_type: inferred_v,
                        inner: dict.inner,
                    }));
                }
                OpCode::Index => {
                    let idx_val = self.pop_value()?;
                    let target_val = self.pop_value()?;
                    self.stack.push(evaluate_index(target_val, idx_val)?);
                }
                OpCode::Slice {
                    has_start,
                    has_end,
                    has_step,
                } => {
                    let step_val = if has_step {
                        Some(self.pop_value()?)
                    } else {
                        None
                    };
                    let end_val = if has_end {
                        Some(self.pop_value()?)
                    } else {
                        None
                    };
                    let start_val = if has_start {
                        Some(self.pop_value()?)
                    } else {
                        None
                    };
                    let target_val = self.pop_value()?;
                    self.stack
                        .push(evaluate_slice(target_val, start_val, end_val, step_val)?);
                }
                OpCode::SetIndex { op } => {
                    let rhs = self.pop_value()?;
                    let idx_val = self.pop_value()?;
                    let target_val = self.pop_value()?;
                    self.exec_set_index(target_val, idx_val, op, rhs)?;
                }
                OpCode::Unary(unary_op) => {
                    let val = self.pop_value()?;
                    self.stack.push(evaluate_unary(unary_op, val)?);
                }
                OpCode::Binary(bin_op) => {
                    let rhs = self.pop_value()?;
                    let lhs = self.pop_value()?;
                    self.stack.push(evaluate_binary(bin_op, lhs, rhs)?);
                }
                OpCode::Compare(cmp_op) => {
                    let rhs = self.pop_value()?;
                    let lhs = self.pop_value()?;
                    self.stack.push(Value::Bool(compare_values(cmp_op, &lhs, &rhs)?));
                }
                OpCode::CmpChainStep { op, fail_ip } => {
                    let rhs = self.pop_value()?;
                    let lhs = self.pop_value()?;
                    if compare_values(op, &lhs, &rhs)? {
                        self.stack.push(rhs);
                    } else {
                        self.stack.push(Value::Bool(false));
                        ip = fail_ip;
                    }
                }
                OpCode::Jump(target) => ip = target,
                OpCode::JumpIfFalse(target) => {
                    if !self.pop_value()?.is_truthy() {
                        ip = target;
                    }
                }
                OpCode::JumpIfFalsePeek(target) => {
                    let top = self.stack.last().ok_or_else(|| {
                        RuntimeError::ValueError("VM operand stack underflow".to_string())
                    })?;
                    if !top.is_truthy() {
                        ip = target;
                    }
                }
                OpCode::JumpIfTruePeek(target) => {
                    let top = self.stack.last().ok_or_else(|| {
                        RuntimeError::ValueError("VM operand stack underflow".to_string())
                    })?;
                    if top.is_truthy() {
                        ip = target;
                    }
                }
                OpCode::InitRange { var_idx, argc } => {
                    let var_name = self.state.program.names[var_idx].clone();
                    let raw_args = self.pop_args(argc)?;
                    let mut vals = Vec::with_capacity(argc);
                    for v in &raw_args {
                        vals.push(expect_int("rangef", v)?);
                    }
                    let (start, stop, step) = match vals.as_slice() {
                        [stop] => (0_i128, i128::from(*stop), 1_i128),
                        [start, stop] => (i128::from(*start), i128::from(*stop), 1_i128),
                        [start, stop, step] => {
                            (i128::from(*start), i128::from(*stop), i128::from(*step))
                        }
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
                    if let Some(existing) = self.symbols.get(&var_name) {
                        if existing.data_type != DataType::Int {
                            return Err(RuntimeError::TypeMismatch {
                                name: var_name,
                                expected: existing.data_type.clone(),
                                actual: DataType::Int,
                            });
                        }
                    }
                    self.iterators.push(LoopIter::Range {
                        var_name,
                        local_slot: None,
                        current: start,
                        stop,
                        step,
                    });
                }
                OpCode::InitRangeLocal {
                    slot,
                    var_idx,
                    argc,
                } => {
                    let base = self.current_locals_base()?;
                    let var_name = self.state.program.names[var_idx].clone();
                    let raw_args = self.pop_args(argc)?;
                    let mut vals = Vec::with_capacity(argc);
                    for v in &raw_args {
                        vals.push(expect_int("rangef", v)?);
                    }
                    let (start, stop, step) = match vals.as_slice() {
                        [stop] => (0_i128, i128::from(*stop), 1_i128),
                        [start, stop] => (i128::from(*start), i128::from(*stop), 1_i128),
                        [start, stop, step] => {
                            (i128::from(*start), i128::from(*stop), i128::from(*step))
                        }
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
                    if let Some((existing_dt, _)) = self.locals.get(base + slot).and_then(|s| s.as_ref()) {
                        if *existing_dt != DataType::Int {
                            return Err(RuntimeError::TypeMismatch {
                                name: var_name,
                                expected: existing_dt.clone(),
                                actual: DataType::Int,
                            });
                        }
                    }
                    self.iterators.push(LoopIter::Range {
                        var_name,
                        local_slot: Some(slot),
                        current: start,
                        stop,
                        step,
                    });
                }
                OpCode::NextRange { exit_ip } => {
                    let mut next_binding = None;
                    if let Some(LoopIter::Range {
                        var_name,
                        local_slot,
                        current,
                        stop,
                        step,
                    }) = self.iterators.last_mut()
                    {
                        if (*step > 0 && *current < *stop) || (*step < 0 && *current > *stop) {
                            next_binding = Some((var_name.clone(), *local_slot, *current as i64));
                            *current += *step;
                        }
                    }
                    if let Some((var_name, local_slot, value)) = next_binding {
                        if let Some(slot) = local_slot {
                            let base = self.current_locals_base()?;
                            self.locals[base + slot] = Some((DataType::Int, Value::Int(value)));
                        } else {
                            self.symbols.save(VariableRecord {
                                name: var_name,
                                data_type: DataType::Int,
                                value: Value::Int(value),
                            });
                        }
                    } else {
                        self.iterators.pop();
                        ip = exit_ip;
                    }
                }
                OpCode::InitIter { var_idx } => {
                    let var_name = self.state.program.names[var_idx].clone();
                    let iter_val = self.pop_value()?;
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
                    if let Some(existing) = self.symbols.get(&var_name) {
                        if existing.data_type != elem_type && !items.is_empty() {
                            return Err(RuntimeError::TypeMismatch {
                                name: var_name,
                                expected: existing.data_type.clone(),
                                actual: elem_type,
                            });
                        }
                    }
                    self.iterators.push(LoopIter::Items {
                        var_name,
                        local_slot: None,
                        items,
                        index: 0,
                    });
                }
                OpCode::InitIterLocal { slot, var_idx } => {
                    let base = self.current_locals_base()?;
                    let var_name = self.state.program.names[var_idx].clone();
                    let iter_val = self.pop_value()?;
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
                    if let Some((existing_dt, _)) = self.locals.get(base + slot).and_then(|s| s.as_ref()) {
                        if *existing_dt != elem_type && !items.is_empty() {
                            return Err(RuntimeError::TypeMismatch {
                                name: var_name,
                                expected: existing_dt.clone(),
                                actual: elem_type,
                            });
                        }
                    }
                    self.iterators.push(LoopIter::Items {
                        var_name,
                        local_slot: Some(slot),
                        items,
                        index: 0,
                    });
                }
                OpCode::NextIter { exit_ip } => {
                    let mut next_binding = None;
                    if let Some(LoopIter::Items {
                        var_name,
                        local_slot,
                        items,
                        index,
                    }) = self.iterators.last_mut()
                    {
                        if *index < items.len() {
                            next_binding = Some((var_name.clone(), *local_slot, items[*index].clone()));
                            *index += 1;
                        }
                    }
                    if let Some((var_name, local_slot, item)) = next_binding {
                        if let Some(slot) = local_slot {
                            let base = self.current_locals_base()?;
                            self.locals[base + slot] = Some((item.data_type(), item));
                        } else {
                            self.symbols.save(VariableRecord {
                                name: var_name,
                                data_type: item.data_type(),
                                value: item,
                            });
                        }
                    } else {
                        self.iterators.pop();
                        ip = exit_ip;
                    }
                }
                OpCode::PopIter => {
                    self.iterators.pop();
                }
                OpCode::DefineFunction(fn_idx) => {
                    let meta = self.state.program.functions[fn_idx].clone();
                    let mut parsed_params = Vec::with_capacity(meta.params.len());
                    for p in &meta.params {
                        let dt = self.state.parse_runtime_type(&p.name, &p.var_type)?;
                        parsed_params.push((p.name.clone(), dt));
                    }
                    let parsed_return = match meta.return_type.as_deref() {
                        Some(rt) => Some(self.state.parse_runtime_type(&meta.name, rt)?),
                        None => None,
                    };
                    self.state.functions.insert(
                        meta.name,
                        Arc::new(VmFunction {
                            params: parsed_params,
                            return_type: parsed_return,
                            entry_ip: meta.entry_ip,
                            local_count: meta.local_count,
                            result_slot: meta.result_slot,
                        }),
                    );
                }
                OpCode::DefineStruct(struct_idx) => {
                    let meta = self.state.program.structs[struct_idx].clone();
                    self.state.struct_names.insert(meta.name.clone());
                    let mut parsed_fields = Vec::with_capacity(meta.fields.len());
                    for f in &meta.fields {
                        let dt = self.state.parse_runtime_type(&f.name, &f.var_type)?;
                        parsed_fields.push((f.name.clone(), dt));
                    }
                    let mut parsed_methods = HashMap::new();
                    for m in &meta.methods {
                        let mut parsed_params = Vec::with_capacity(m.params.len());
                        for p in &m.params {
                            let dt = self.state.parse_runtime_type(&p.name, &p.var_type)?;
                            parsed_params.push((p.name.clone(), dt));
                        }
                        let parsed_return = match m.return_type.as_deref() {
                            Some(rt) => Some(self.state.parse_runtime_type(&m.name, rt)?),
                            None => None,
                        };
                        let short_name = m
                            .name
                            .rsplit('.')
                            .next()
                            .unwrap_or(m.name.as_str())
                            .to_string();
                        parsed_methods.insert(
                            short_name,
                            Arc::new(VmFunction {
                                params: parsed_params,
                                return_type: parsed_return,
                                entry_ip: m.entry_ip,
                                local_count: m.local_count,
                                result_slot: m.result_slot,
                            }),
                        );
                    }
                    self.state.structs.insert(
                        meta.name,
                        Arc::new(VmStruct {
                            fields: parsed_fields,
                            invariant_entry_ip: meta.invariant_entry_ip,
                            methods: parsed_methods,
                        }),
                    );
                }
                OpCode::DefineEnum(enum_idx) => {
                    let meta = self.state.program.enums[enum_idx].clone();
                    self.state.enum_names.insert(meta.name.clone());
                    let mut parsed_variants = HashMap::new();
                    for (v_name, payload_types) in &meta.variants {
                        let mut parsed_payload = Vec::with_capacity(payload_types.len());
                        for pt in payload_types {
                            parsed_payload.push(self.state.parse_runtime_type(v_name, pt)?);
                        }
                        parsed_variants.insert(v_name.clone(), parsed_payload);
                    }
                    self.state.enums.insert(
                        meta.name,
                        Arc::new(VmEnum {
                            variants: parsed_variants,
                        }),
                    );
                }
                OpCode::CallBuiltin { func, argc, mode } => {
                    let args = self.pop_args(argc)?;
                    let ret = evaluate_builtin_values(
                        func,
                        args,
                        self.output,
                        self.input,
                        self.fs,
                        self.env,
                    )?;
                    self.deliver_return(mode, builtin_name(func), ret)?;
                }
                OpCode::Call {
                    name_idx,
                    argc,
                    mode,
                } => {
                    let name = self.state.program.names[name_idx].clone();
                    let args = self.pop_args(argc)?;
                    if let Some(struct_rec) = self.state.structs.get(&name).cloned() {
                        if let Some(new_ip) =
                            self.begin_construct_struct(&name, &struct_rec, args, mode, ip)?
                        {
                            ip = new_ip;
                        }
                    } else if let Some(func) = self.state.functions.get(&name).cloned() {
                        ip = self.begin_call_function(&name, &func, args, mode, ip)?;
                    } else {
                        return Err(RuntimeError::UndefinedFunction(name));
                    }
                }
                OpCode::LoadMemberOrUnitEnum {
                    base_var_idx,
                    member_idx,
                } => {
                    let member = self.state.program.names[member_idx].clone();
                    let target_val = if let Some(v_idx) = base_var_idx {
                        let base_name = self.state.program.names[v_idx].clone();
                        if self.symbols.get(&base_name).is_none()
                            && self.state.enums.contains_key(&base_name)
                        {
                            let val = self.construct_enum(&base_name, &member, Vec::new())?;
                            self.stack.push(val);
                            continue;
                        }
                        self.symbols
                            .get(&base_name)
                            .map(|r| r.value.clone())
                            .ok_or_else(|| RuntimeError::UndefinedVariable(base_name))?
                    } else {
                        self.pop_value()?
                    };
                    let Value::Struct(struct_data) = target_val else {
                        return Err(RuntimeError::InvalidArgumentType {
                            func: "field access",
                            expected: "struct",
                            actual: target_val.data_type(),
                        });
                    };
                    let field_val = {
                        let guard = struct_data.fields.lock().expect("struct lock poisoned");
                        guard
                            .iter()
                            .find(|(f_name, _)| f_name == &member)
                            .map(|(_, v)| v.clone())
                            .ok_or_else(|| RuntimeError::UndefinedVariable(member))?
                    };
                    self.stack.push(field_val);
                }
                OpCode::PushReceiverOrEnum {
                    base_var_idx,
                    method_idx,
                } => {
                    let base_name = self.state.program.names[base_var_idx].clone();
                    if self.symbols.get(&base_name).is_none()
                        && self.state.enums.contains_key(&base_name)
                    {
                        let variant = self.state.program.names[method_idx].clone();
                        self.pending_receivers.push(PendingReceiver::Enum {
                            enum_name: base_name,
                            variant,
                        });
                    } else {
                        let val = self
                            .symbols
                            .get(&base_name)
                            .map(|r| r.value.clone())
                            .ok_or_else(|| RuntimeError::UndefinedVariable(base_name))?;
                        self.pending_receivers.push(PendingReceiver::Object(val));
                    }
                }
                OpCode::CallMethodOrEnum {
                    method_idx,
                    argc,
                    mode,
                    from_receiver_stack,
                } => {
                    let method = self.state.program.names[method_idx].clone();
                    let args = self.pop_args(argc)?;
                    let receiver = if from_receiver_stack {
                        self.pending_receivers.pop().ok_or_else(|| {
                            RuntimeError::ValueError("VM receiver stack underflow".to_string())
                        })?
                    } else {
                        PendingReceiver::Object(self.pop_value()?)
                    };
                    match receiver {
                        PendingReceiver::Enum { enum_name, variant } => {
                            let val = self.construct_enum(&enum_name, &variant, args)?;
                            self.deliver_return(mode, &variant, Some(val))?;
                        }
                        PendingReceiver::Object(target_val) => {
                            ip = self.begin_call_method(target_val, &method, args, mode, ip)?;
                        }
                    }
                }
                OpCode::SetField { field_idx, op } => {
                    let rhs = self.pop_value()?;
                    let target_val = self.pop_value()?;
                    let field = self.state.program.names[field_idx].clone();
                    if let Some(new_ip) = self.exec_set_field(target_val, &field, op, rhs, ip)? {
                        ip = new_ip;
                    }
                }
                OpCode::StoreReturnValue => {
                    let mut val = self.pop_value()?;
                    let (fn_name, expected, result_slot, locals_base) = match self.frames.last() {
                        Some(frame) => match &frame.kind {
                            FrameKind::Function {
                                name,
                                return_type: Some(rt),
                                result_slot,
                                ..
                            }
                            | FrameKind::Method {
                                name,
                                return_type: Some(rt),
                                result_slot,
                                ..
                            } => (name.clone(), rt.clone(), *result_slot, frame.locals_base),
                            _ => {
                                return Err(RuntimeError::ValueError(
                                    "VM return value stored outside value-returning frame"
                                        .to_string(),
                                ));
                            }
                        },
                        None => {
                            return Err(RuntimeError::ValueError(
                                "VM return value stored outside value-returning frame".to_string(),
                            ));
                        }
                    };
                    val.apply_expected_type(&expected);
                    if !val.matches_type(&expected) {
                        return Err(RuntimeError::ReturnTypeMismatch {
                            name: fn_name,
                            expected,
                            actual: val.data_type(),
                        });
                    }
                    if let Some(slot) = result_slot {
                        self.locals[locals_base + slot] = Some((expected, val.clone()));
                    } else {
                        self.symbols.save(VariableRecord {
                            name: "result".to_string(),
                            data_type: expected,
                            value: val.clone(),
                        });
                    }
                    if let Some(frame) = self.frames.last_mut() {
                        match &mut frame.kind {
                            FrameKind::Function { pending_return, .. }
                            | FrameKind::Method { pending_return, .. } => {
                                *pending_return = Some(val);
                            }
                            _ => {}
                        }
                    }
                }
                OpCode::Return => {
                    let frame = self.frames.pop().ok_or_else(|| {
                        RuntimeError::ValueError("VM call frame underflow".to_string())
                    })?;
                    self.iterators.truncate(frame.iter_base);
                    self.locals.truncate(frame.locals_base);
                    self.unwind_scopes_to(frame.scope_base);
                    if self.call_depth > 0 {
                        self.call_depth -= 1;
                    }
                    match frame.kind {
                        FrameKind::Function {
                            name,
                            mode,
                            pending_return,
                            ..
                        } => {
                            self.deliver_return(mode, &name, pending_return)?;
                            if frame.return_ip == RETURN_HALT {
                                return Ok(executed);
                            }
                            ip = frame.return_ip;
                        }
                        FrameKind::Method {
                            name,
                            struct_name,
                            struct_data,
                            mode,
                            pending_return,
                            ..
                        } => {
                            let inv_ip = self
                                .state
                                .structs
                                .get(&struct_name)
                                .and_then(|s| s.invariant_entry_ip);
                            if let Some(entry_ip) = inv_ip {
                                let fields = struct_data
                                    .fields
                                    .lock()
                                    .expect("struct lock poisoned")
                                    .clone();
                                let scope_base = self.scope_depth;
                                let locals_base = self.locals.len();
                                self.push_scope();
                                for (f_name, f_val) in fields {
                                    self.symbols.save(VariableRecord {
                                        name: f_name,
                                        data_type: f_val.data_type(),
                                        value: f_val,
                                    });
                                }
                                self.frames.push(CallFrame {
                                    return_ip: frame.return_ip,
                                    iter_base: self.iterators.len(),
                                    scope_base,
                                    locals_base,
                                    kind: FrameKind::MethodInvariant {
                                        name,
                                        struct_name,
                                        mode,
                                        pending_return,
                                    },
                                });
                                ip = entry_ip;
                            } else {
                                self.deliver_return(mode, &name, pending_return)?;
                                if frame.return_ip == RETURN_HALT {
                                    return Ok(executed);
                                }
                                ip = frame.return_ip;
                            }
                        }
                        _ => {
                            return Err(RuntimeError::ValueError(
                                "VM unexpected invariant frame at RETURN".to_string(),
                            ));
                        }
                    }
                }
                OpCode::InvariantDone => {
                    let frame = self.frames.pop().ok_or_else(|| {
                        RuntimeError::ValueError("VM invariant frame underflow".to_string())
                    })?;
                    self.iterators.truncate(frame.iter_base);
                    self.unwind_scopes_to(frame.scope_base);
                    match frame.kind {
                        FrameKind::ConstructInvariant {
                            struct_name,
                            fields,
                            mode,
                        } => {
                            let val = Value::Struct(StructData::new(struct_name.clone(), fields));
                            self.deliver_return(mode, &struct_name, Some(val))?;
                        }
                        FrameKind::FieldInvariant {
                            struct_data,
                            field_name,
                            new_value,
                            ..
                        } => {
                            let mut guard = struct_data.fields.lock().expect("struct lock poisoned");
                            for (f_name, f_val) in guard.iter_mut() {
                                if f_name == &field_name {
                                    *f_val = new_value;
                                    break;
                                }
                            }
                        }
                        FrameKind::MethodInvariant {
                            name,
                            mode,
                            pending_return,
                            ..
                        } => {
                            self.deliver_return(mode, &name, pending_return)?;
                        }
                        _ => {
                            return Err(RuntimeError::ValueError(
                                "VM unexpected frame at INVARIANT_DONE".to_string(),
                            ));
                        }
                    }
                    if frame.return_ip == RETURN_HALT {
                        return Ok(executed);
                    }
                    ip = frame.return_ip;
                }
                OpCode::RaiseMissingReturn => match self.frames.last().map(|f| &f.kind) {
                    Some(FrameKind::Function {
                        name,
                        return_type: Some(expected),
                        ..
                    })
                    | Some(FrameKind::Method {
                        name,
                        return_type: Some(expected),
                        ..
                    }) => {
                        return Err(RuntimeError::MissingReturnValue {
                            name: name.clone(),
                            expected: expected.clone(),
                        });
                    }
                    _ => {
                        return Err(RuntimeError::ValueError(
                            "VM missing return outside value-returning function".to_string(),
                        ));
                    }
                },
                OpCode::RaiseUnexpectedReturn => {
                    let name = self.current_callable_name().to_string();
                    return Err(RuntimeError::UnexpectedReturnValue { name });
                }
                OpCode::Assert { has_message } => {
                    let msg = if has_message {
                        Some(self.pop_value()?.to_string())
                    } else {
                        None
                    };
                    if !self.pop_value()?.is_truthy() {
                        return Err(RuntimeError::AssertionError(
                            msg.unwrap_or_else(|| "assertion failed".to_string()),
                        ));
                    }
                }
                OpCode::CheckRequires(clause_index) => {
                    if !self.pop_value()?.is_truthy() {
                        return Err(RuntimeError::PreconditionError {
                            name: self.current_callable_name().to_string(),
                            clause_index,
                        });
                    }
                }
                OpCode::CheckEnsures(clause_index) => {
                    if !self.pop_value()?.is_truthy() {
                        return Err(RuntimeError::PostconditionError {
                            name: self.current_callable_name().to_string(),
                            clause_index,
                        });
                    }
                }
                OpCode::CheckInvariant(clause_index) => {
                    if !self.pop_value()?.is_truthy() {
                        return Err(RuntimeError::PreconditionError {
                            name: self.current_callable_name().to_string(),
                            clause_index,
                        });
                    }
                }
                OpCode::MatchArm {
                    pattern_idx,
                    next_arm_ip,
                    binding_slots,
                } => {
                    let pattern = self.state.program.patterns[pattern_idx].clone();
                    let subj_val = self.stack.last().ok_or_else(|| {
                        RuntimeError::ValueError("VM operand stack underflow in match".to_string())
                    })?;
                    let matched = match_pattern(&pattern, subj_val, binding_slots.is_some())?;
                    if let Some(bindings) = matched {
                        self.stack.pop();
                        if let Some(slots) = binding_slots {
                            let base = self.current_locals_base()?;
                            for (slot_opt, (_, val)) in slots.into_iter().zip(bindings.into_iter()) {
                                if let Some(slot) = slot_opt {
                                    self.locals[base + slot] = Some((val.data_type(), val));
                                }
                            }
                        } else if !bindings.is_empty() {
                            self.push_block_scope();
                            for (name, val) in bindings {
                                self.symbols.save(VariableRecord {
                                    name,
                                    data_type: val.data_type(),
                                    value: val,
                                });
                            }
                        }
                    } else {
                        ip = next_arm_ip;
                    }
                }
                OpCode::RaiseMatchFailure => {
                    let subj_val = self.pop_value()?;
                    return Err(RuntimeError::ValueError(format!(
                        "Non-exhaustive match failure for value '{}'",
                        subj_val
                    )));
                }
            }
        }
    }

    fn begin_call_function(
        &mut self,
        name: &str,
        func: &VmFunction,
        args: Vec<Value>,
        mode: CallMode,
        return_ip: usize,
    ) -> Result<usize, RuntimeError> {
        if args.len() != func.params.len() {
            return Err(RuntimeError::ArityMismatch {
                name: name.to_string(),
                expected: func.params.len(),
                actual: args.len(),
            });
        }
        if self.call_depth >= MAX_RECURSION_DEPTH {
            return Err(RuntimeError::RecursionLimitExceeded);
        }
        let mut bound = Vec::with_capacity(args.len());
        for (mut val, (param_name, expected_type)) in args.into_iter().zip(func.params.iter()) {
            val.apply_expected_type(expected_type);
            if !val.matches_type(expected_type) {
                return Err(RuntimeError::TypeMismatch {
                    name: param_name.clone(),
                    expected: expected_type.clone(),
                    actual: val.data_type(),
                });
            }
            bound.push((param_name.clone(), expected_type.clone(), val));
        }

        let scope_base = self.scope_depth;
        let iter_base = self.iterators.len();
        let locals_base = self.locals.len();
        self.locals.resize(locals_base + func.local_count, None);
        self.call_depth += 1;
        for (slot, (_param_name, param_type, val)) in bound.into_iter().enumerate() {
            self.locals[locals_base + slot] = Some((param_type, val));
        }
        self.frames.push(CallFrame {
            return_ip,
            iter_base,
            scope_base,
            locals_base,
            kind: FrameKind::Function {
                name: name.to_string(),
                return_type: func.return_type.clone(),
                result_slot: func.result_slot,
                mode,
                pending_return: None,
            },
        });
        Ok(func.entry_ip)
    }

    fn begin_call_method(
        &mut self,
        target_val: Value,
        method: &str,
        args: Vec<Value>,
        mode: CallMode,
        return_ip: usize,
    ) -> Result<usize, RuntimeError> {
        let Value::Struct(struct_data) = target_val else {
            return Err(RuntimeError::InvalidArgumentType {
                func: "method call",
                expected: "struct",
                actual: target_val.data_type(),
            });
        };
        let struct_rec = self
            .state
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

        if args.len() != method_rec.params.len() {
            return Err(RuntimeError::ArityMismatch {
                name: full_name,
                expected: method_rec.params.len(),
                actual: args.len(),
            });
        }
        if self.call_depth >= MAX_RECURSION_DEPTH {
            return Err(RuntimeError::RecursionLimitExceeded);
        }

        let mut bound = Vec::with_capacity(args.len());
        for (mut val, (param_name, expected_type)) in args.into_iter().zip(method_rec.params.iter())
        {
            val.apply_expected_type(expected_type);
            if !val.matches_type(expected_type) {
                return Err(RuntimeError::TypeMismatch {
                    name: param_name.clone(),
                    expected: expected_type.clone(),
                    actual: val.data_type(),
                });
            }
            bound.push((param_name.clone(), expected_type.clone(), val));
        }

        let scope_base = self.scope_depth;
        let iter_base = self.iterators.len();
        let locals_base = self.locals.len();
        self.locals.resize(locals_base + method_rec.local_count, None);
        self.call_depth += 1;
        self.locals[locals_base] = Some((
            DataType::Struct(struct_data.struct_name.clone()),
            Value::Struct(struct_data.clone()),
        ));
        for (idx, (_param_name, param_type, val)) in bound.into_iter().enumerate() {
            self.locals[locals_base + 1 + idx] = Some((param_type, val));
        }
        self.frames.push(CallFrame {
            return_ip,
            iter_base,
            scope_base,
            locals_base,
            kind: FrameKind::Method {
                name: full_name,
                struct_name: struct_data.struct_name.clone(),
                struct_data,
                return_type: method_rec.return_type.clone(),
                result_slot: method_rec.result_slot,
                mode,
                pending_return: None,
            },
        });
        Ok(method_rec.entry_ip)
    }

    fn begin_construct_struct(
        &mut self,
        name: &str,
        struct_rec: &VmStruct,
        args: Vec<Value>,
        mode: CallMode,
        return_ip: usize,
    ) -> Result<Option<usize>, RuntimeError> {
        if args.len() != struct_rec.fields.len() {
            return Err(RuntimeError::ArityMismatch {
                name: name.to_string(),
                expected: struct_rec.fields.len(),
                actual: args.len(),
            });
        }
        let mut field_values = Vec::with_capacity(args.len());
        for (mut val, (field_name, expected_type)) in args.into_iter().zip(struct_rec.fields.iter())
        {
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

        if let Some(inv_ip) = struct_rec.invariant_entry_ip {
            let scope_base = self.scope_depth;
            self.push_scope();
            for (f_name, f_val) in &field_values {
                self.symbols.save(VariableRecord {
                    name: f_name.clone(),
                    data_type: f_val.data_type(),
                    value: f_val.clone(),
                });
            }
            self.frames.push(CallFrame {
                return_ip,
                iter_base: self.iterators.len(),
                scope_base,
                locals_base: self.locals.len(),
                kind: FrameKind::ConstructInvariant {
                    struct_name: name.to_string(),
                    fields: field_values,
                    mode,
                },
            });
            return Ok(Some(inv_ip));
        }

        let val = Value::Struct(StructData::new(name.to_string(), field_values));
        self.deliver_return(mode, name, Some(val))?;
        Ok(None)
    }

    fn construct_enum(
        &mut self,
        enum_name: &str,
        variant: &str,
        args: Vec<Value>,
    ) -> Result<Value, RuntimeError> {
        let enum_rec = self
            .state
            .enums
            .get(enum_name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(enum_name.to_string()))?;
        let full_name = format!("{}.{}", enum_name, variant);
        let expected_payload = enum_rec
            .variants
            .get(variant)
            .ok_or_else(|| RuntimeError::UndefinedFunction(full_name.clone()))?;
        if args.len() != expected_payload.len() {
            return Err(RuntimeError::ArityMismatch {
                name: full_name,
                expected: expected_payload.len(),
                actual: args.len(),
            });
        }
        let mut payload = Vec::with_capacity(args.len());
        for (idx, (mut val, expected_dt)) in
            args.into_iter().zip(expected_payload.iter()).enumerate()
        {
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

    fn exec_set_index(
        &mut self,
        target_val: Value,
        idx_val: Value,
        op: Option<RuntimeBinaryOp>,
        rhs: Value,
    ) -> Result<(), RuntimeError> {
        match target_val {
            Value::List(list) => {
                let idx = expect_int("index", &idx_val)?;
                let mut guard = list.items.lock().expect("list lock poisoned");
                let pos = resolve_index(idx, guard.len(), "list")?;
                let current_elem = guard[pos].clone();
                let mut new_elem = match op {
                    None => rhs,
                    Some(bin_op) => evaluate_binary(bin_op, current_elem, rhs)?,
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
                Ok(())
            }
            Value::Dict(dict) => {
                let Some(dk) = DictKey::from_value(&idx_val) else {
                    return Err(RuntimeError::InvalidArgumentType {
                        func: "dict index",
                        expected: "str, int, or bool",
                        actual: idx_val.data_type(),
                    });
                };
                if let Some(expected_k) = &dict.key_type {
                    if idx_val.data_type() != *expected_k {
                        return Err(RuntimeError::TypeMismatch {
                            name: "dict key".to_string(),
                            expected: expected_k.clone(),
                            actual: idx_val.data_type(),
                        });
                    }
                }
                let mut guard = dict.inner.lock().expect("dict lock poisoned");
                let mut new_val = match op {
                    None => rhs,
                    Some(bin_op) => {
                        let existing = guard
                            .get(&dk)
                            .cloned()
                            .ok_or_else(|| RuntimeError::KeyError(format!("{}", idx_val)))?;
                        evaluate_binary(bin_op, existing, rhs)?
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
                guard.insert(idx_val, dk, new_val);
                Ok(())
            }
            other => Err(RuntimeError::InvalidArgumentType {
                func: "index assignment",
                expected: "list or dict",
                actual: other.data_type(),
            }),
        }
    }

    fn exec_set_field(
        &mut self,
        target_val: Value,
        field: &str,
        op: Option<RuntimeBinaryOp>,
        rhs: Value,
        return_ip: usize,
    ) -> Result<Option<usize>, RuntimeError> {
        let Value::Struct(struct_data) = target_val else {
            return Err(RuntimeError::InvalidArgumentType {
                func: "field assignment",
                expected: "struct",
                actual: target_val.data_type(),
            });
        };
        let struct_rec = self
            .state
            .structs
            .get(&struct_data.struct_name)
            .cloned()
            .ok_or_else(|| RuntimeError::UndefinedFunction(struct_data.struct_name.clone()))?;
        let (_, field_dt) = struct_rec
            .fields
            .iter()
            .find(|(f_name, _)| f_name == field)
            .ok_or_else(|| RuntimeError::UndefinedVariable(field.to_string()))?;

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

        if let Some(inv_ip) = struct_rec.invariant_entry_ip {
            let scope_base = self.scope_depth;
            self.push_scope();
            for (f_name, f_val) in candidate_fields {
                self.symbols.save(VariableRecord {
                    name: f_name,
                    data_type: f_val.data_type(),
                    value: f_val,
                });
            }
            self.frames.push(CallFrame {
                return_ip,
                iter_base: self.iterators.len(),
                scope_base,
                locals_base: self.locals.len(),
                kind: FrameKind::FieldInvariant {
                    struct_name: struct_data.struct_name.clone(),
                    struct_data,
                    field_name: field.to_string(),
                    new_value: new_val,
                },
            });
            return Ok(Some(inv_ip));
        }

        let mut guard = struct_data.fields.lock().expect("struct lock poisoned");
        for (f_name, f_val) in guard.iter_mut() {
            if f_name == field {
                *f_val = new_val;
                break;
            }
        }
        Ok(None)
    }
}

fn frame_label(kind: &FrameKind) -> &str {
    match kind {
        FrameKind::Function { name, .. } | FrameKind::Method { name, .. } => name.as_str(),
        FrameKind::ConstructInvariant { struct_name, .. }
        | FrameKind::FieldInvariant { struct_name, .. }
        | FrameKind::MethodInvariant { struct_name, .. } => struct_name.as_str(),
    }
}

fn match_pattern(
    pattern: &RuntimeMatchPattern,
    subj_val: &Value,
    keep_wildcards: bool,
) -> Result<Option<Vec<(String, Value)>>, RuntimeError> {
    let matched = match (pattern, subj_val) {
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
                if keep_wildcards || b_name != "_" {
                    out.push((b_name.clone(), b_val.clone()));
                }
            }
            Some(out)
        }
        (RuntimeMatchPattern::None, Value::None) => Some(Vec::new()),
        (RuntimeMatchPattern::Some { binding }, val) if !matches!(val, Value::None) => {
            if !keep_wildcards && binding == "_" {
                Some(Vec::new())
            } else {
                Some(vec![(binding.clone(), val.clone())])
            }
        }
        (RuntimeMatchPattern::Ok { binding }, Value::Result(ResultData::Ok { value, .. })) => {
            if !keep_wildcards && binding == "_" {
                Some(Vec::new())
            } else {
                Some(vec![(binding.clone(), (**value).clone())])
            }
        }
        (RuntimeMatchPattern::Err { binding }, Value::Result(ResultData::Err { error, .. })) => {
            if !keep_wildcards && binding == "_" {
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
    Ok(matched)
}
