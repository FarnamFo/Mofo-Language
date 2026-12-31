use std::collections::{HashMap, VecDeque};

use crate::runtime::domain::entities::bytecode::{
    BytecodeEnum, BytecodeFunction, BytecodeProgram, BytecodeStruct, CallMode, Constant, OpCode,
};
use crate::runtime::domain::entities::instruction::{
    EvalExpr, Instruction, RuntimeBinaryOp, RuntimeBuiltin, RuntimeContracts, RuntimeMatchPattern,
    RuntimeParam,
};
use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::shared::errors::SourceSpan;

struct LoopContext {
    continue_ip: usize,
    break_jumps: Vec<usize>,
    scope_depth: usize,
    iter_depth: usize,
    has_iter: bool,
}

struct FnContext {
    has_return_type: bool,
    ensures_jumps: Vec<usize>,
    local_scopes: Vec<HashMap<String, usize>>,
    local_count: usize,
}

impl FnContext {
    fn new(has_return_type: bool, params: &[RuntimeParam], is_method: bool) -> Self {
        let mut root = HashMap::new();
        let mut next_slot = 0usize;
        if is_method {
            root.insert("self".to_string(), next_slot);
            next_slot += 1;
        }
        for p in params {
            root.insert(p.name.clone(), next_slot);
            next_slot += 1;
        }
        Self {
            has_return_type,
            ensures_jumps: Vec::new(),
            local_scopes: vec![root],
            local_count: next_slot,
        }
    }

    fn alloc_local(&mut self) -> usize {
        let slot = self.local_count;
        self.local_count += 1;
        slot
    }

    fn lookup_local(&self, name: &str) -> Option<usize> {
        for scope in self.local_scopes.iter().rev() {
            if let Some(&slot) = scope.get(name) {
                return Some(slot);
            }
        }
        None
    }

    fn bind_local(&mut self, name: &str, slot: usize) {
        if let Some(scope) = self.local_scopes.last_mut() {
            scope.insert(name.to_string(), slot);
        }
    }

    fn push_scope(&mut self) {
        self.local_scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.local_scopes.len() > 1 {
            self.local_scopes.pop();
        }
    }
}

enum FunctionSlot {
    TopLevel(usize),
    StructMethod { struct_idx: usize, method_idx: usize },
}

enum DeferredBody {
    Function {
        slot: FunctionSlot,
        label: String,
        params: Vec<RuntimeParam>,
        is_method: bool,
        contracts: RuntimeContracts,
        body: Vec<Instruction>,
        has_return_type: bool,
    },
    StructInvariants {
        struct_idx: usize,
        label: String,
        invariants: Vec<EvalExpr>,
        invariant_spans: Vec<Option<SourceSpan>>,
    },
}

/// Compiles runtime `Instruction` trees into flat stack bytecode inside a `BytecodeProgram`.
pub struct BytecodeCompiler<'a> {
    program: &'a mut BytecodeProgram,
    loops: Vec<LoopContext>,
    current_fn: Option<FnContext>,
    scope_depth: usize,
    iter_depth: usize,
    current_span: Option<SourceSpan>,
    deferred: VecDeque<DeferredBody>,
}

impl BytecodeCompiler<'_> {
    /// Compiles a fresh standalone `BytecodeProgram` from top-level instructions.
    pub fn compile(instructions: &[Instruction]) -> Result<BytecodeProgram, RuntimeError> {
        let mut program = BytecodeProgram::new();
        Self::compile_into(&mut program, instructions, false)?;
        Ok(program)
    }

    /// Appends compiled bytecode for `instructions` into `program`, returning its entry `ip`.
    pub fn compile_into(
        program: &mut BytecodeProgram,
        instructions: &[Instruction],
        print_top_level_exprs: bool,
    ) -> Result<usize, RuntimeError> {
        let entry_ip = program.code.len();
        let label = if entry_ip == 0 {
            "main".to_string()
        } else {
            format!("chunk_{}", entry_ip)
        };
        program.add_label(entry_ip, label);

        let mut compiler = BytecodeCompiler {
            program,
            loops: Vec::new(),
            current_fn: None,
            scope_depth: 0,
            iter_depth: 0,
            current_span: None,
            deferred: VecDeque::new(),
        };

        for instruction in instructions {
            if print_top_level_exprs {
                match instruction {
                    Instruction::At(span, inner) => {
                        if let Instruction::Evaluate(expr) = inner.as_ref() {
                            let prev = compiler.current_span;
                            compiler.current_span = Some(*span);
                            let res = compiler.compile_eval_expr(expr, CallMode::PrintIfSome);
                            compiler.current_span = prev;
                            res?;
                            continue;
                        }
                    }
                    Instruction::Evaluate(expr) => {
                        compiler.compile_eval_expr(expr, CallMode::PrintIfSome)?;
                        continue;
                    }
                    _ => {}
                }
            }
            compiler.compile_stmt(instruction)?;
        }
        compiler.emit(OpCode::Halt);

        while let Some(job) = compiler.deferred.pop_front() {
            match job {
                DeferredBody::Function {
                    slot,
                    label,
                    params,
                    is_method,
                    contracts,
                    body,
                    has_return_type,
                } => compiler.compile_deferred_function(
                    slot,
                    label,
                    params,
                    is_method,
                    contracts,
                    body,
                    has_return_type,
                )?,
                DeferredBody::StructInvariants {
                    struct_idx,
                    label,
                    invariants,
                    invariant_spans,
                } => compiler.compile_deferred_invariants(
                    struct_idx,
                    label,
                    invariants,
                    invariant_spans,
                )?,
            }
        }

        Ok(entry_ip)
    }
}

impl<'a> BytecodeCompiler<'a> {

    fn emit(&mut self, op: OpCode) -> usize {
        let ip = self.program.code.len();
        self.program.code.push(op);
        self.program.spans.push(self.current_span);
        ip
    }

    fn patch_jump(&mut self, ip: usize, target: usize) {
        match &mut self.program.code[ip] {
            OpCode::Jump(t)
            | OpCode::JumpIfFalse(t)
            | OpCode::JumpIfFalsePeek(t)
            | OpCode::JumpIfTruePeek(t) => *t = target,
            OpCode::CmpChainStep { fail_ip, .. } => *fail_ip = target,
            OpCode::NextRange { exit_ip } | OpCode::NextIter { exit_ip } => *exit_ip = target,
            OpCode::MatchArm { next_arm_ip, .. } => *next_arm_ip = target,
            other => panic!("attempted to patch non-jump opcode: {:?}", other),
        }
    }

    fn compile_block(&mut self, instructions: &[Instruction]) -> Result<(), RuntimeError> {
        for instr in instructions {
            self.compile_stmt(instr)?;
        }
        Ok(())
    }

    fn compile_stmt(&mut self, instruction: &Instruction) -> Result<(), RuntimeError> {
        match instruction {
            Instruction::At(span, inner) => {
                let prev = self.current_span;
                self.current_span = Some(*span);
                let res = self.compile_stmt(inner);
                self.current_span = prev;
                res?;
            }
            Instruction::Print(expr) => {
                self.compile_expr(expr)?;
                self.emit(OpCode::Print);
            }
            Instruction::Assert { condition, message } => {
                self.compile_expr(condition)?;
                let has_message = if let Some(msg_expr) = message {
                    self.compile_expr(msg_expr)?;
                    true
                } else {
                    false
                };
                self.emit(OpCode::Assert { has_message });
            }
            Instruction::Evaluate(expr) => {
                self.compile_eval_expr(expr, CallMode::Discard)?;
            }
            Instruction::Assign {
                name,
                var_type,
                value,
            } => {
                self.compile_expr(value)?;
                let name_idx = self.program.intern_name(name);
                let type_idx = self.program.intern_name(var_type);
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    let slot = fn_ctx.alloc_local();
                    fn_ctx.bind_local(name, slot);
                    self.emit(OpCode::DeclareLocal {
                        slot,
                        name_idx,
                        type_idx,
                    });
                } else {
                    self.emit(OpCode::DeclareVar { name_idx, type_idx });
                }
            }
            Instruction::Reassign { name, op, value } => {
                let name_idx = self.program.intern_name(name);
                let local_slot = self.current_fn.as_ref().and_then(|ctx| ctx.lookup_local(name));
                match op {
                    None => {
                        self.compile_expr(value)?;
                    }
                    Some(bin_op) => {
                        if let Some(slot) = local_slot {
                            self.emit(OpCode::LoadLocal { slot, name_idx });
                        } else {
                            self.emit(OpCode::LoadVar(name_idx));
                        }
                        self.compile_expr(value)?;
                        self.emit(OpCode::Binary(*bin_op));
                    }
                }
                if let Some(slot) = local_slot {
                    self.emit(OpCode::StoreLocal { slot, name_idx });
                } else {
                    self.emit(OpCode::StoreExisting { name_idx });
                }
            }
            Instruction::IndexReassign {
                target,
                index,
                op,
                value,
            } => {
                self.compile_expr(target)?;
                self.compile_expr(index)?;
                self.compile_expr(value)?;
                self.emit(OpCode::SetIndex { op: *op });
            }
            Instruction::FieldReassign {
                target,
                field,
                op,
                value,
            } => {
                self.compile_expr(target)?;
                self.compile_expr(value)?;
                let field_idx = self.program.intern_name(field);
                self.emit(OpCode::SetField { field_idx, op: *op });
            }
            Instruction::StructDef {
                name,
                fields,
                invariants,
                invariant_spans,
                methods,
            } => {
                let struct_idx = self.program.structs.len();
                let mut compiled_methods = Vec::with_capacity(methods.len());
                for (method_idx, m) in methods.iter().enumerate() {
                    compiled_methods.push(BytecodeFunction {
                        name: format!("{}.{}", name, m.name),
                        params: m.params.clone(),
                        return_type: m.return_type.clone(),
                        entry_ip: 0,
                        ensures_ip: 0,
                        local_count: 0,
                        result_slot: None,
                    });
                    self.deferred.push_back(DeferredBody::Function {
                        slot: FunctionSlot::StructMethod {
                            struct_idx,
                            method_idx,
                        },
                        label: format!("method {}.{}", name, m.name),
                        params: m.params.clone(),
                        is_method: true,
                        contracts: m.contracts.clone(),
                        body: m.body.clone(),
                        has_return_type: m.return_type.is_some(),
                    });
                }
                self.program.structs.push(BytecodeStruct {
                    name: name.clone(),
                    fields: fields.clone(),
                    invariant_entry_ip: None,
                    methods: compiled_methods,
                });
                if !invariants.is_empty() {
                    self.deferred.push_back(DeferredBody::StructInvariants {
                        struct_idx,
                        label: format!("invariant {}", name),
                        invariants: invariants.clone(),
                        invariant_spans: invariant_spans.clone(),
                    });
                }
                self.emit(OpCode::DefineStruct(struct_idx));
            }
            Instruction::EnumDef { name, variants } => {
                let enum_idx = self.program.enums.len();
                let var_list = variants
                    .iter()
                    .map(|v| (v.name.clone(), v.payload_types.clone()))
                    .collect();
                self.program.enums.push(BytecodeEnum {
                    name: name.clone(),
                    variants: var_list,
                });
                self.emit(OpCode::DefineEnum(enum_idx));
            }
            Instruction::FunctionDef {
                name,
                params,
                return_type,
                contracts,
                body,
            } => {
                let fn_idx = self.program.functions.len();
                self.program.functions.push(BytecodeFunction {
                    name: name.clone(),
                    params: params.clone(),
                    return_type: return_type.clone(),
                    entry_ip: 0,
                    ensures_ip: 0,
                    local_count: 0,
                    result_slot: None,
                });
                self.deferred.push_back(DeferredBody::Function {
                    slot: FunctionSlot::TopLevel(fn_idx),
                    label: format!("fn {}", name),
                    params: params.clone(),
                    is_method: false,
                    contracts: contracts.clone(),
                    body: body.clone(),
                    has_return_type: return_type.is_some(),
                });
                self.emit(OpCode::DefineFunction(fn_idx));
            }
            Instruction::Match { subject, arms } => {
                self.compile_expr(subject)?;
                let mut end_jumps = Vec::with_capacity(arms.len());
                for arm in arms {
                    let prev_arm_span = self.current_span;
                    if let Some(s) = arm.span {
                        self.current_span = Some(s);
                    }
                    let pat_idx = self.program.add_pattern(arm.pattern.clone());
                    let binding_slots = if let Some(fn_ctx) = self.current_fn.as_mut() {
                        fn_ctx.push_scope();
                        let slots = allocate_pattern_slots(&arm.pattern, fn_ctx);
                        Some(slots)
                    } else {
                        None
                    };
                    let arm_jump = self.emit(OpCode::MatchArm {
                        pattern_idx: pat_idx,
                        next_arm_ip: 0,
                        binding_slots: binding_slots.clone(),
                    });
                    let pushes_scope = binding_slots.is_none() && pattern_has_bindings(&arm.pattern);
                    if pushes_scope {
                        self.scope_depth += 1;
                    }
                    self.compile_block(&arm.body)?;
                    if self.current_fn.is_some() {
                        self.current_fn.as_mut().expect("fn ctx").pop_scope();
                    }
                    if pushes_scope {
                        self.scope_depth -= 1;
                        self.emit(OpCode::PopScope);
                    }
                    let end_jmp = self.emit(OpCode::Jump(0));
                    end_jumps.push(end_jmp);
                    let next_ip = self.program.code.len();
                    self.patch_jump(arm_jump, next_ip);
                    self.current_span = prev_arm_span;
                }
                self.emit(OpCode::RaiseMatchFailure);
                let match_end = self.program.code.len();
                for jmp in end_jumps {
                    self.patch_jump(jmp, match_end);
                }
            }
            Instruction::If {
                branches,
                else_body,
            } => {
                let mut end_jumps = Vec::new();
                for (cond, body) in branches {
                    self.compile_expr(cond)?;
                    let false_jmp = self.emit(OpCode::JumpIfFalse(0));
                    if let Some(fn_ctx) = self.current_fn.as_mut() {
                        fn_ctx.push_scope();
                    }
                    self.compile_block(body)?;
                    if let Some(fn_ctx) = self.current_fn.as_mut() {
                        fn_ctx.pop_scope();
                    }
                    let end_jmp = self.emit(OpCode::Jump(0));
                    end_jumps.push(end_jmp);
                    let next_ip = self.program.code.len();
                    self.patch_jump(false_jmp, next_ip);
                }
                if let Some(body) = else_body {
                    if let Some(fn_ctx) = self.current_fn.as_mut() {
                        fn_ctx.push_scope();
                    }
                    self.compile_block(body)?;
                    if let Some(fn_ctx) = self.current_fn.as_mut() {
                        fn_ctx.pop_scope();
                    }
                }
                let end_ip = self.program.code.len();
                for jmp in end_jumps {
                    self.patch_jump(jmp, end_ip);
                }
            }
            Instruction::While { condition, body } => {
                let cond_ip = self.program.code.len();
                self.compile_expr(condition)?;
                let exit_jmp = self.emit(OpCode::JumpIfFalse(0));

                self.loops.push(LoopContext {
                    continue_ip: cond_ip,
                    break_jumps: Vec::new(),
                    scope_depth: self.scope_depth,
                    iter_depth: self.iter_depth,
                    has_iter: false,
                });
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.push_scope();
                }
                self.compile_block(body)?;
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.pop_scope();
                }
                self.emit(OpCode::Jump(cond_ip));

                let exit_ip = self.program.code.len();
                self.patch_jump(exit_jmp, exit_ip);
                let loop_ctx = self.loops.pop().expect("loop stack balanced");
                for brk in loop_ctx.break_jumps {
                    self.patch_jump(brk, exit_ip);
                }
            }
            Instruction::ForRange {
                var_name,
                args,
                body,
            } => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                let var_idx = self.program.intern_name(var_name);
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    let slot = fn_ctx.lookup_local(var_name).unwrap_or_else(|| {
                        let s = fn_ctx.alloc_local();
                        fn_ctx.bind_local(var_name, s);
                        s
                    });
                    self.emit(OpCode::InitRangeLocal {
                        slot,
                        var_idx,
                        argc: args.len(),
                    });
                } else {
                    self.emit(OpCode::InitRange {
                        var_idx,
                        argc: args.len(),
                    });
                }
                self.iter_depth += 1;

                let head_ip = self.program.code.len();
                let next_jmp = self.emit(OpCode::NextRange { exit_ip: 0 });
                self.loops.push(LoopContext {
                    continue_ip: head_ip,
                    break_jumps: Vec::new(),
                    scope_depth: self.scope_depth,
                    iter_depth: self.iter_depth,
                    has_iter: true,
                });
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.push_scope();
                }
                self.compile_block(body)?;
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.pop_scope();
                }
                self.emit(OpCode::Jump(head_ip));

                let exit_ip = self.program.code.len();
                self.patch_jump(next_jmp, exit_ip);
                let loop_ctx = self.loops.pop().expect("loop stack balanced");
                self.iter_depth -= 1;
                for brk in loop_ctx.break_jumps {
                    self.patch_jump(brk, exit_ip);
                }
            }
            Instruction::ForEach {
                var_name,
                iterable,
                body,
            } => {
                self.compile_expr(iterable)?;
                let var_idx = self.program.intern_name(var_name);
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    let slot = fn_ctx.lookup_local(var_name).unwrap_or_else(|| {
                        let s = fn_ctx.alloc_local();
                        fn_ctx.bind_local(var_name, s);
                        s
                    });
                    self.emit(OpCode::InitIterLocal { slot, var_idx });
                } else {
                    self.emit(OpCode::InitIter { var_idx });
                }
                self.iter_depth += 1;

                let head_ip = self.program.code.len();
                let next_jmp = self.emit(OpCode::NextIter { exit_ip: 0 });
                self.loops.push(LoopContext {
                    continue_ip: head_ip,
                    break_jumps: Vec::new(),
                    scope_depth: self.scope_depth,
                    iter_depth: self.iter_depth,
                    has_iter: true,
                });
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.push_scope();
                }
                self.compile_block(body)?;
                if let Some(fn_ctx) = self.current_fn.as_mut() {
                    fn_ctx.pop_scope();
                }
                self.emit(OpCode::Jump(head_ip));

                let exit_ip = self.program.code.len();
                self.patch_jump(next_jmp, exit_ip);
                let loop_ctx = self.loops.pop().expect("loop stack balanced");
                self.iter_depth -= 1;
                for brk in loop_ctx.break_jumps {
                    self.patch_jump(brk, exit_ip);
                }
            }
            Instruction::Return(expr) => {
                if let Some(fn_ctx) = self.current_fn.as_ref() {
                    let has_ret = fn_ctx.has_return_type;
                    if let Some(ret_expr) = expr {
                        self.compile_expr(ret_expr)?;
                        for _ in 0..self.scope_depth {
                            self.emit(OpCode::PopScope);
                        }
                        if has_ret {
                            self.emit(OpCode::StoreReturnValue);
                        } else {
                            self.emit(OpCode::RaiseUnexpectedReturn);
                        }
                    } else {
                        for _ in 0..self.scope_depth {
                            self.emit(OpCode::PopScope);
                        }
                        if has_ret {
                            self.emit(OpCode::RaiseMissingReturn);
                        }
                    }
                    let jmp = self.emit(OpCode::Jump(0));
                    self.current_fn
                        .as_mut()
                        .expect("fn context exists")
                        .ensures_jumps
                        .push(jmp);
                } else {
                    if let Some(ret_expr) = expr {
                        self.compile_expr(ret_expr)?;
                        self.emit(OpCode::Pop);
                    }
                    self.emit(OpCode::Halt);
                }
            }
            Instruction::Break => {
                let Some(loop_ref) = self.loops.last() else {
                    return Err(RuntimeError::ControlFlow(
                        "'break' outside loop".to_string(),
                    ));
                };
                let scopes_to_pop = self.scope_depth - loop_ref.scope_depth;
                let iters_to_pop =
                    (self.iter_depth - loop_ref.iter_depth) + usize::from(loop_ref.has_iter);
                for _ in 0..scopes_to_pop {
                    self.emit(OpCode::PopScope);
                }
                for _ in 0..iters_to_pop {
                    self.emit(OpCode::PopIter);
                }
                let brk_jmp = self.emit(OpCode::Jump(0));
                self.loops
                    .last_mut()
                    .expect("loop exists")
                    .break_jumps
                    .push(brk_jmp);
            }
            Instruction::Continue => {
                let Some(loop_ref) = self.loops.last() else {
                    return Err(RuntimeError::ControlFlow(
                        "'continue' outside loop".to_string(),
                    ));
                };
                let scopes_to_pop = self.scope_depth - loop_ref.scope_depth;
                let iters_to_pop = self.iter_depth - loop_ref.iter_depth;
                let continue_ip = loop_ref.continue_ip;
                for _ in 0..scopes_to_pop {
                    self.emit(OpCode::PopScope);
                }
                for _ in 0..iters_to_pop {
                    self.emit(OpCode::PopIter);
                }
                self.emit(OpCode::Jump(continue_ip));
            }
            Instruction::Pass => {}
        }
        Ok(())
    }

    fn compile_eval_expr(&mut self, expr: &EvalExpr, mode: CallMode) -> Result<(), RuntimeError> {
        match expr {
            EvalExpr::FunctionCall { name, args } => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                let name_idx = self.program.intern_name(name);
                self.emit(OpCode::Call {
                    name_idx,
                    argc: args.len(),
                    mode,
                });
            }
            EvalExpr::MethodCall {
                object,
                method,
                args,
            } => {
                self.compile_method_call(object, method, args, mode)?;
            }
            EvalExpr::BuiltinCall {
                func:
                    func @ (RuntimeBuiltin::Appendf
                    | RuntimeBuiltin::Sortf
                    | RuntimeBuiltin::Writef),
                args,
            } => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                self.emit(OpCode::CallBuiltin {
                    func: *func,
                    argc: args.len(),
                    mode: CallMode::Discard,
                });
            }
            other => {
                self.compile_expr(other)?;
                match mode {
                    CallMode::PushValue => {}
                    CallMode::Discard => {
                        self.emit(OpCode::Pop);
                    }
                    CallMode::PrintIfSome => {
                        self.emit(OpCode::Print);
                    }
                }
            }
        }
        Ok(())
    }

    fn compile_method_call(
        &mut self,
        object: &EvalExpr,
        method: &str,
        args: &[EvalExpr],
        mode: CallMode,
    ) -> Result<(), RuntimeError> {
        let method_idx = self.program.intern_name(method);
        if let EvalExpr::Variable(base_name) = object {
            let base_var_idx = self.program.intern_name(base_name);
            if let Some(slot) = self
                .current_fn
                .as_ref()
                .and_then(|ctx| ctx.lookup_local(base_name))
            {
                self.emit(OpCode::LoadLocal {
                    slot,
                    name_idx: base_var_idx,
                });
                for arg in args {
                    self.compile_expr(arg)?;
                }
                self.emit(OpCode::CallMethodOrEnum {
                    method_idx,
                    argc: args.len(),
                    mode,
                    from_receiver_stack: false,
                });
            } else {
                self.emit(OpCode::PushReceiverOrEnum {
                    base_var_idx,
                    method_idx,
                });
                for arg in args {
                    self.compile_expr(arg)?;
                }
                self.emit(OpCode::CallMethodOrEnum {
                    method_idx,
                    argc: args.len(),
                    mode,
                    from_receiver_stack: true,
                });
            }
        } else {
            self.compile_expr(object)?;
            for arg in args {
                self.compile_expr(arg)?;
            }
            self.emit(OpCode::CallMethodOrEnum {
                method_idx,
                argc: args.len(),
                mode,
                from_receiver_stack: false,
            });
        }
        Ok(())
    }

    fn compile_expr(&mut self, expr: &EvalExpr) -> Result<(), RuntimeError> {
        match expr {
            EvalExpr::Variable(name) => {
                let idx = self.program.intern_name(name);
                if let Some(slot) = self.current_fn.as_ref().and_then(|ctx| ctx.lookup_local(name))
                {
                    self.emit(OpCode::LoadLocal {
                        slot,
                        name_idx: idx,
                    });
                } else {
                    self.emit(OpCode::LoadVar(idx));
                }
            }
            EvalExpr::StringLiteral(s) => {
                let idx = self.program.add_constant(Constant::Str(s.clone()));
                self.emit(OpCode::Const(idx));
            }
            EvalExpr::IntLiteral(n) => {
                let idx = self.program.add_constant(Constant::Int(*n));
                self.emit(OpCode::Const(idx));
            }
            EvalExpr::FloatLiteral(f) => {
                let idx = self.program.add_constant(Constant::Float(*f));
                self.emit(OpCode::Const(idx));
            }
            EvalExpr::BoolLiteral(b) => {
                let idx = self.program.add_constant(Constant::Bool(*b));
                self.emit(OpCode::Const(idx));
            }
            EvalExpr::NoneLiteral => {
                let idx = self.program.add_constant(Constant::None);
                self.emit(OpCode::Const(idx));
            }
            EvalExpr::ListLiteral(items) => {
                for item in items {
                    self.compile_expr(item)?;
                }
                self.emit(OpCode::BuildList(items.len()));
            }
            EvalExpr::DictLiteral(entries) => {
                for (k, v) in entries {
                    self.compile_expr(k)?;
                    self.compile_expr(v)?;
                }
                self.emit(OpCode::BuildDict(entries.len()));
            }
            EvalExpr::Index { target, index } => {
                self.compile_expr(target)?;
                self.compile_expr(index)?;
                self.emit(OpCode::Index);
            }
            EvalExpr::Slice {
                target,
                start,
                end,
                step,
            } => {
                self.compile_expr(target)?;
                let has_start = if let Some(s) = start {
                    self.compile_expr(s)?;
                    true
                } else {
                    false
                };
                let has_end = if let Some(e) = end {
                    self.compile_expr(e)?;
                    true
                } else {
                    false
                };
                let has_step = if let Some(st) = step {
                    self.compile_expr(st)?;
                    true
                } else {
                    false
                };
                self.emit(OpCode::Slice {
                    has_start,
                    has_end,
                    has_step,
                });
            }
            EvalExpr::Unary { op, operand } => {
                self.compile_expr(operand)?;
                self.emit(OpCode::Unary(*op));
            }
            EvalExpr::Binary {
                op: RuntimeBinaryOp::And,
                left,
                right,
            } => {
                self.compile_expr(left)?;
                let skip = self.emit(OpCode::JumpIfFalsePeek(0));
                self.emit(OpCode::Pop);
                self.compile_expr(right)?;
                let end = self.program.code.len();
                self.patch_jump(skip, end);
            }
            EvalExpr::Binary {
                op: RuntimeBinaryOp::Or,
                left,
                right,
            } => {
                self.compile_expr(left)?;
                let skip = self.emit(OpCode::JumpIfTruePeek(0));
                self.emit(OpCode::Pop);
                self.compile_expr(right)?;
                let end = self.program.code.len();
                self.patch_jump(skip, end);
            }
            EvalExpr::Binary { op, left, right } => {
                self.compile_expr(left)?;
                self.compile_expr(right)?;
                self.emit(OpCode::Binary(*op));
            }
            EvalExpr::Comparison { left, comparisons } => {
                self.compile_expr(left)?;
                let mut fail_jumps = Vec::new();
                for (idx, (op, rhs)) in comparisons.iter().enumerate() {
                    self.compile_expr(rhs)?;
                    if idx + 1 == comparisons.len() {
                        self.emit(OpCode::Compare(*op));
                    } else {
                        let fail_jmp = self.emit(OpCode::CmpChainStep {
                            op: *op,
                            fail_ip: 0,
                        });
                        fail_jumps.push(fail_jmp);
                    }
                }
                let end_ip = self.program.code.len();
                for jmp in fail_jumps {
                    self.patch_jump(jmp, end_ip);
                }
            }
            EvalExpr::BuiltinCall { func, args } => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                self.emit(OpCode::CallBuiltin {
                    func: *func,
                    argc: args.len(),
                    mode: CallMode::PushValue,
                });
            }
            EvalExpr::FunctionCall { name, args } => {
                for arg in args {
                    self.compile_expr(arg)?;
                }
                let name_idx = self.program.intern_name(name);
                self.emit(OpCode::Call {
                    name_idx,
                    argc: args.len(),
                    mode: CallMode::PushValue,
                });
            }
            EvalExpr::MemberAccess { object, member } => {
                let member_idx = self.program.intern_name(member);
                if let EvalExpr::Variable(base_name) = object.as_ref() {
                    let base_var_idx = self.program.intern_name(base_name);
                    if let Some(slot) = self
                        .current_fn
                        .as_ref()
                        .and_then(|ctx| ctx.lookup_local(base_name))
                    {
                        self.emit(OpCode::LoadLocal {
                            slot,
                            name_idx: base_var_idx,
                        });
                        self.emit(OpCode::LoadMemberOrUnitEnum {
                            base_var_idx: None,
                            member_idx,
                        });
                    } else {
                        self.emit(OpCode::LoadMemberOrUnitEnum {
                            base_var_idx: Some(base_var_idx),
                            member_idx,
                        });
                    }
                } else {
                    self.compile_expr(object)?;
                    self.emit(OpCode::LoadMemberOrUnitEnum {
                        base_var_idx: None,
                        member_idx,
                    });
                }
            }
            EvalExpr::MethodCall {
                object,
                method,
                args,
            } => {
                self.compile_method_call(object, method, args, CallMode::PushValue)?;
            }
        }
        Ok(())
    }

    fn compile_deferred_function(
        &mut self,
        slot: FunctionSlot,
        label: String,
        params: Vec<RuntimeParam>,
        is_method: bool,
        contracts: RuntimeContracts,
        body: Vec<Instruction>,
        has_return_type: bool,
    ) -> Result<(), RuntimeError> {
        let entry_ip = self.program.code.len();
        self.program.add_label(entry_ip, label);

        let prev_span = self.current_span;
        let prev_fn = self
            .current_fn
            .replace(FnContext::new(has_return_type, &params, is_method));
        let prev_loops = std::mem::take(&mut self.loops);
        let prev_scope = self.scope_depth;
        let prev_iter = self.iter_depth;
        self.scope_depth = 0;
        self.iter_depth = 0;

        for (idx, req) in contracts.requires.iter().enumerate() {
            self.current_span = contracts.requires_spans.get(idx).copied().flatten();
            self.compile_expr(req)?;
            self.emit(OpCode::CheckRequires(idx));
        }

        self.compile_block(&body)?;
        if has_return_type {
            self.emit(OpCode::RaiseMissingReturn);
        }

        let ensures_ip = self.program.code.len();
        let result_slot = if has_return_type {
            let fn_ctx = self.current_fn.as_mut().expect("fn context set");
            let r_slot = fn_ctx.alloc_local();
            fn_ctx.bind_local("result", r_slot);
            Some(r_slot)
        } else {
            None
        };
        let ensures_jumps = std::mem::take(
            &mut self
                .current_fn
                .as_mut()
                .expect("fn context set")
                .ensures_jumps,
        );
        for jmp in ensures_jumps {
            self.patch_jump(jmp, ensures_ip);
        }

        for (idx, ens) in contracts.ensures.iter().enumerate() {
            self.current_span = contracts.ensures_spans.get(idx).copied().flatten();
            self.compile_expr(ens)?;
            self.emit(OpCode::CheckEnsures(idx));
        }
        self.emit(OpCode::Return);
        self.current_span = prev_span;

        let finished_ctx = self.current_fn.take().expect("fn context set");
        let local_count = finished_ctx.local_count;
        self.current_fn = prev_fn;
        self.loops = prev_loops;
        self.scope_depth = prev_scope;
        self.iter_depth = prev_iter;

        match slot {
            FunctionSlot::TopLevel(fn_idx) => {
                self.program.functions[fn_idx].entry_ip = entry_ip;
                self.program.functions[fn_idx].ensures_ip = ensures_ip;
                self.program.functions[fn_idx].local_count = local_count;
                self.program.functions[fn_idx].result_slot = result_slot;
            }
            FunctionSlot::StructMethod {
                struct_idx,
                method_idx,
            } => {
                self.program.structs[struct_idx].methods[method_idx].entry_ip = entry_ip;
                self.program.structs[struct_idx].methods[method_idx].ensures_ip = ensures_ip;
                self.program.structs[struct_idx].methods[method_idx].local_count = local_count;
                self.program.structs[struct_idx].methods[method_idx].result_slot = result_slot;
            }
        }
        Ok(())
    }

    fn compile_deferred_invariants(
        &mut self,
        struct_idx: usize,
        label: String,
        invariants: Vec<EvalExpr>,
        invariant_spans: Vec<Option<SourceSpan>>,
    ) -> Result<(), RuntimeError> {
        let entry_ip = self.program.code.len();
        self.program.add_label(entry_ip, label);
        self.program.structs[struct_idx].invariant_entry_ip = Some(entry_ip);

        let prev_span = self.current_span;
        for (idx, inv) in invariants.iter().enumerate() {
            self.current_span = invariant_spans.get(idx).copied().flatten();
            self.compile_expr(inv)?;
            self.emit(OpCode::CheckInvariant(idx));
        }
        self.emit(OpCode::InvariantDone);
        self.current_span = prev_span;
        Ok(())
    }
}

fn allocate_pattern_slots(
    pattern: &RuntimeMatchPattern,
    fn_ctx: &mut FnContext,
) -> Vec<Option<usize>> {
    match pattern {
        RuntimeMatchPattern::EnumVariant { bindings, .. } => bindings
            .iter()
            .map(|b| {
                if b == "_" {
                    None
                } else {
                    let s = fn_ctx.alloc_local();
                    fn_ctx.bind_local(b, s);
                    Some(s)
                }
            })
            .collect(),
        RuntimeMatchPattern::Some { binding }
        | RuntimeMatchPattern::Ok { binding }
        | RuntimeMatchPattern::Err { binding } => {
            if binding == "_" {
                vec![None]
            } else {
                let s = fn_ctx.alloc_local();
                fn_ctx.bind_local(binding, s);
                vec![Some(s)]
            }
        }
        RuntimeMatchPattern::None
        | RuntimeMatchPattern::BoolLiteral(_)
        | RuntimeMatchPattern::IntLiteral(_)
        | RuntimeMatchPattern::StrLiteral(_)
        | RuntimeMatchPattern::Wildcard => Vec::new(),
    }
}

fn pattern_has_bindings(pattern: &RuntimeMatchPattern) -> bool {
    match pattern {
        RuntimeMatchPattern::EnumVariant { bindings, .. } => bindings.iter().any(|b| b != "_"),
        RuntimeMatchPattern::Some { binding }
        | RuntimeMatchPattern::Ok { binding }
        | RuntimeMatchPattern::Err { binding } => binding != "_",
        RuntimeMatchPattern::None
        | RuntimeMatchPattern::BoolLiteral(_)
        | RuntimeMatchPattern::IntLiteral(_)
        | RuntimeMatchPattern::StrLiteral(_)
        | RuntimeMatchPattern::Wildcard => false,
    }
}
