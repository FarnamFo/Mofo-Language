/// High-level statement constructs recognized by the Mofo grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    Print,
    Assert,
    Expression,
    Assignment,
    Reassignment,
    IndexReassignment,
    If,
    While,
    ForRange,
    ForEach,
    FunctionDef,
    Return,
    Break,
    Continue,
    Pass,
}
