use crate::runtime::domain::entities::variable::VariableRecord;

/// Port for storing and resolving runtime variables across lexical scopes.
pub trait SymbolRepository {
    fn get(&self, name: &str) -> Option<&VariableRecord>;
    fn save(&mut self, record: VariableRecord);
    fn update_existing(&mut self, record: VariableRecord) -> bool;
    fn push_scope(&mut self);
    fn pop_scope(&mut self);
    /// Pushes a nested lexical block scope (e.g., `match` arm bindings) inside the current frame.
    fn push_block_scope(&mut self) {
        self.push_scope();
    }
    /// Pops the innermost nested lexical block scope.
    fn pop_block_scope(&mut self) {
        self.pop_scope();
    }
}
