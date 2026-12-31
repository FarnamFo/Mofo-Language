use std::fmt;

use crate::runtime::domain::entities::instruction::{
    RuntimeBinaryOp, RuntimeBuiltin, RuntimeCompareOp, RuntimeMatchPattern, RuntimeParam,
    RuntimeUnaryOp,
};
use crate::shared::errors::SourceSpan;

/// Constant-pool entry referenced by `OpCode::Const`.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    None,
}

impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(n) => write!(f, "{}", n),
            Self::Float(n) => {
                let s = format!("{}", n);
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    write!(f, "{}.0", s)
                } else {
                    f.write_str(&s)
                }
            }
            Self::Str(s) => write!(f, "{:?}", s),
            Self::Bool(b) => f.write_str(if *b { "True" } else { "False" }),
            Self::None => f.write_str("None"),
        }
    }
}

/// Controls how a call instruction handles its callee's return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMode {
    /// Push the return value onto the operand stack; error if callee is void.
    PushValue,
    /// Discard the return value (normal statement-position call).
    Discard,
    /// Print the return value if non-void (REPL top-level auto-print).
    PrintIfSome,
}

/// Single flat stack-machine instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpCode {
    Const(usize),
    Pop,
    Print,

    LoadVar(usize),
    DeclareVar {
        name_idx: usize,
        type_idx: usize,
    },
    StoreExisting {
        name_idx: usize,
    },
    LoadLocal {
        slot: usize,
        name_idx: usize,
    },
    DeclareLocal {
        slot: usize,
        name_idx: usize,
        type_idx: usize,
    },
    StoreLocal {
        slot: usize,
        name_idx: usize,
    },
    PopScope,

    BuildList(usize),
    BuildDict(usize),
    Index,
    Slice {
        has_start: bool,
        has_end: bool,
        has_step: bool,
    },
    SetIndex {
        op: Option<RuntimeBinaryOp>,
    },

    Unary(RuntimeUnaryOp),
    Binary(RuntimeBinaryOp),
    Compare(RuntimeCompareOp),
    CmpChainStep {
        op: RuntimeCompareOp,
        fail_ip: usize,
    },

    Jump(usize),
    JumpIfFalse(usize),
    JumpIfFalsePeek(usize),
    JumpIfTruePeek(usize),
    Halt,

    InitRange {
        var_idx: usize,
        argc: usize,
    },
    InitRangeLocal {
        slot: usize,
        var_idx: usize,
        argc: usize,
    },
    NextRange {
        exit_ip: usize,
    },
    InitIter {
        var_idx: usize,
    },
    InitIterLocal {
        slot: usize,
        var_idx: usize,
    },
    NextIter {
        exit_ip: usize,
    },
    PopIter,

    DefineFunction(usize),
    DefineStruct(usize),
    DefineEnum(usize),

    CallBuiltin {
        func: RuntimeBuiltin,
        argc: usize,
        mode: CallMode,
    },
    Call {
        name_idx: usize,
        argc: usize,
        mode: CallMode,
    },
    LoadMemberOrUnitEnum {
        base_var_idx: Option<usize>,
        member_idx: usize,
    },
    PushReceiverOrEnum {
        base_var_idx: usize,
        method_idx: usize,
    },
    CallMethodOrEnum {
        method_idx: usize,
        argc: usize,
        mode: CallMode,
        from_receiver_stack: bool,
    },
    SetField {
        field_idx: usize,
        op: Option<RuntimeBinaryOp>,
    },

    StoreReturnValue,
    Return,
    InvariantDone,
    RaiseMissingReturn,
    RaiseUnexpectedReturn,

    Assert {
        has_message: bool,
    },
    CheckRequires(usize),
    CheckEnsures(usize),
    CheckInvariant(usize),

    MatchArm {
        pattern_idx: usize,
        next_arm_ip: usize,
        binding_slots: Option<Vec<Option<usize>>>,
    },
    RaiseMatchFailure,
}

/// Compiled metadata for a user-defined function or struct method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeFunction {
    pub name: String,
    pub params: Vec<RuntimeParam>,
    pub return_type: Option<String>,
    pub entry_ip: usize,
    pub ensures_ip: usize,
    pub local_count: usize,
    pub result_slot: Option<usize>,
}

/// Compiled metadata for a `struct` definition and its methods/invariants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeStruct {
    pub name: String,
    pub fields: Vec<RuntimeParam>,
    pub invariant_entry_ip: Option<usize>,
    pub methods: Vec<BytecodeFunction>,
}

/// Compiled metadata for an `enum` definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeEnum {
    pub name: String,
    pub variants: Vec<(String, Vec<String>)>,
}

/// Flat label attached to a bytecode offset for human/JSON disassembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BytecodeLabel {
    pub ip: usize,
    pub name: String,
}

/// Contiguous flat stack bytecode program with shared constant, name, and metadata pools.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BytecodeProgram {
    pub code: Vec<OpCode>,
    pub spans: Vec<Option<SourceSpan>>,
    pub constants: Vec<Constant>,
    pub names: Vec<String>,
    pub patterns: Vec<RuntimeMatchPattern>,
    pub functions: Vec<BytecodeFunction>,
    pub structs: Vec<BytecodeStruct>,
    pub enums: Vec<BytecodeEnum>,
    pub labels: Vec<BytecodeLabel>,
}

impl BytecodeProgram {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_constant(&mut self, constant: Constant) -> usize {
        if let Some(pos) = self.constants.iter().position(|c| c == &constant) {
            return pos;
        }
        let idx = self.constants.len();
        self.constants.push(constant);
        idx
    }

    pub fn intern_name(&mut self, name: &str) -> usize {
        if let Some(pos) = self.names.iter().position(|n| n == name) {
            return pos;
        }
        let idx = self.names.len();
        self.names.push(name.to_string());
        idx
    }

    pub fn add_pattern(&mut self, pattern: RuntimeMatchPattern) -> usize {
        let idx = self.patterns.len();
        self.patterns.push(pattern);
        idx
    }

    pub fn add_label(&mut self, ip: usize, name: String) {
        self.labels.push(BytecodeLabel { ip, name });
    }

    /// Formats a single opcode with resolved constant/name annotations.
    pub fn format_opcode(&self, op: &OpCode) -> String {
        match op {
            OpCode::Const(i) => format!("CONST {} ({})", i, self.constants[*i]),
            OpCode::Pop => "POP".to_string(),
            OpCode::Print => "PRINT".to_string(),
            OpCode::LoadVar(i) => format!("LOAD_VAR {} ({})", i, self.names[*i]),
            OpCode::DeclareVar { name_idx, type_idx } => format!(
                "DECLARE_VAR {} ({}: {})",
                name_idx, self.names[*name_idx], self.names[*type_idx]
            ),
            OpCode::StoreExisting { name_idx } => {
                format!("STORE_VAR {} ({})", name_idx, self.names[*name_idx])
            }
            OpCode::LoadLocal { slot, name_idx } => {
                format!("LOAD_LOCAL #{} ({})", slot, self.names[*name_idx])
            }
            OpCode::DeclareLocal {
                slot,
                name_idx,
                type_idx,
            } => format!(
                "DECLARE_LOCAL #{} ({}: {})",
                slot, self.names[*name_idx], self.names[*type_idx]
            ),
            OpCode::StoreLocal { slot, name_idx } => {
                format!("STORE_LOCAL #{} ({})", slot, self.names[*name_idx])
            }
            OpCode::PopScope => "POP_SCOPE".to_string(),
            OpCode::BuildList(n) => format!("BUILD_LIST {}", n),
            OpCode::BuildDict(n) => format!("BUILD_DICT {}", n),
            OpCode::Index => "INDEX".to_string(),
            OpCode::Slice {
                has_start,
                has_end,
                has_step,
            } => format!("SLICE ({},{},{})", *has_start as u8, *has_end as u8, *has_step as u8),
            OpCode::SetIndex { op } => match op {
                Some(b) => format!("SET_INDEX {:?}", b),
                None => "SET_INDEX".to_string(),
            },
            OpCode::Unary(u) => format!("UNARY {:?}", u),
            OpCode::Binary(b) => format!("BINARY {:?}", b),
            OpCode::Compare(c) => format!("COMPARE {:?}", c),
            OpCode::CmpChainStep { op, fail_ip } => {
                format!("CMP_CHAIN {:?} -> {}", op, fail_ip)
            }
            OpCode::Jump(t) => format!("JUMP {}", t),
            OpCode::JumpIfFalse(t) => format!("JUMP_IF_FALSE {}", t),
            OpCode::JumpIfFalsePeek(t) => format!("JUMP_IF_FALSE_PEEK {}", t),
            OpCode::JumpIfTruePeek(t) => format!("JUMP_IF_TRUE_PEEK {}", t),
            OpCode::Halt => "HALT".to_string(),
            OpCode::InitRange { var_idx, argc } => {
                format!("INIT_RANGE {} ({}) argc={}", var_idx, self.names[*var_idx], argc)
            }
            OpCode::InitRangeLocal {
                slot,
                var_idx,
                argc,
            } => format!(
                "INIT_RANGE_LOCAL #{} ({}) argc={}",
                slot, self.names[*var_idx], argc
            ),
            OpCode::NextRange { exit_ip } => format!("NEXT_RANGE -> {}", exit_ip),
            OpCode::InitIter { var_idx } => {
                format!("INIT_ITER {} ({})", var_idx, self.names[*var_idx])
            }
            OpCode::InitIterLocal { slot, var_idx } => {
                format!("INIT_ITER_LOCAL #{} ({})", slot, self.names[*var_idx])
            }
            OpCode::NextIter { exit_ip } => format!("NEXT_ITER -> {}", exit_ip),
            OpCode::PopIter => "POP_ITER".to_string(),
            OpCode::DefineFunction(i) => {
                format!("DEF_FN {} ({})", i, self.functions[*i].name)
            }
            OpCode::DefineStruct(i) => {
                format!("DEF_STRUCT {} ({})", i, self.structs[*i].name)
            }
            OpCode::DefineEnum(i) => format!("DEF_ENUM {} ({})", i, self.enums[*i].name),
            OpCode::CallBuiltin { func, argc, mode } => {
                format!("CALL_BUILTIN {:?} argc={} {:?}", func, argc, mode)
            }
            OpCode::Call {
                name_idx,
                argc,
                mode,
            } => format!(
                "CALL {} ({}) argc={} {:?}",
                name_idx, self.names[*name_idx], argc, mode
            ),
            OpCode::LoadMemberOrUnitEnum {
                base_var_idx,
                member_idx,
            } => match base_var_idx {
                Some(b) => format!(
                    "LOAD_MEMBER {}.{}",
                    self.names[*b], self.names[*member_idx]
                ),
                None => format!("LOAD_MEMBER .{}", self.names[*member_idx]),
            },
            OpCode::PushReceiverOrEnum {
                base_var_idx,
                method_idx,
            } => format!(
                "PUSH_RECV {}.{}",
                self.names[*base_var_idx], self.names[*method_idx]
            ),
            OpCode::CallMethodOrEnum {
                method_idx,
                argc,
                mode,
                from_receiver_stack,
            } => format!(
                "CALL_METHOD .{} argc={} {:?} recv_stack={}",
                self.names[*method_idx], argc, mode, from_receiver_stack
            ),
            OpCode::SetField { field_idx, op } => match op {
                Some(b) => format!("SET_FIELD .{} {:?}", self.names[*field_idx], b),
                None => format!("SET_FIELD .{}", self.names[*field_idx]),
            },
            OpCode::StoreReturnValue => "STORE_RET".to_string(),
            OpCode::Return => "RETURN".to_string(),
            OpCode::InvariantDone => "INVARIANT_DONE".to_string(),
            OpCode::RaiseMissingReturn => "RAISE_MISSING_RETURN".to_string(),
            OpCode::RaiseUnexpectedReturn => "RAISE_UNEXPECTED_RETURN".to_string(),
            OpCode::Assert { has_message } => format!("ASSERT msg={}", has_message),
            OpCode::CheckRequires(i) => format!("CHECK_REQUIRES #{}", i + 1),
            OpCode::CheckEnsures(i) => format!("CHECK_ENSURES #{}", i + 1),
            OpCode::CheckInvariant(i) => format!("CHECK_INVARIANT #{}", i + 1),
            OpCode::MatchArm {
                pattern_idx,
                next_arm_ip,
                ..
            } => format!("MATCH_ARM pat={} -> {}", pattern_idx, next_arm_ip),
            OpCode::RaiseMatchFailure => "RAISE_MATCH_FAILURE".to_string(),
        }
    }

    /// Returns disassembly lines with labels and instruction offsets.
    pub fn disassemble_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (ip, op) in self.code.iter().enumerate() {
            for label in &self.labels {
                if label.ip == ip {
                    out.push(format!("{}:", label.name));
                }
            }
            if let Some(Some(span)) = self.spans.get(ip) {
                out.push(format!(
                    "  {:04}  {}  ; {}:{}",
                    ip,
                    self.format_opcode(op),
                    span.line,
                    span.column
                ));
            } else {
                out.push(format!("  {:04}  {}", ip, self.format_opcode(op)));
            }
        }
        out
    }

    /// Renders a complete human-readable disassembly string.
    pub fn disassemble(&self) -> String {
        self.disassemble_lines().join("\n")
    }
}
