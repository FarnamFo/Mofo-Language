use crate::runtime::domain::entities::variable::VariableRecord;

/// Port for storing and resolving runtime variables across lexical scopes.
pub trait SymbolRepository {
    fn get(&self, name: &str) -> Option<&VariableRecord>;
    fn save(&mut self, record: VariableRecord);
    fn update_existing(&mut self, record: VariableRecord) -> bool;
    fn push_scope(&mut self);
    fn pop_scope(&mut self);
}
