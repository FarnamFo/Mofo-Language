/// High-level statement constructs recognized by the Mofo grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    Print,
    Assert,
    Expression,
    Assignment,
    Reassignment,
    If,
    While,
    ForRange,
    FunctionDef,
    Return,
    Break,
    Continue,
    Pass,
}
