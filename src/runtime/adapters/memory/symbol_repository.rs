use std::collections::HashMap;

use crate::runtime::domain::entities::variable::VariableRecord;
use crate::runtime::ports::symbol_repository::SymbolRepository;

/// In-memory HashMap-backed `SymbolRepository` adapter supporting call-stack scopes.
#[derive(Debug)]
pub struct InMemorySymbolRepository {
    scopes: Vec<HashMap<String, VariableRecord>>,
}

impl Default for InMemorySymbolRepository {
    fn default() -> Self {
        Self {
            scopes: vec![HashMap::new()],
        }
    }
}

impl InMemorySymbolRepository {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SymbolRepository for InMemorySymbolRepository {
    fn get(&self, name: &str) -> Option<&VariableRecord> {
        self.scopes
            .last()
            .and_then(|local| local.get(name))
            .or_else(|| self.scopes.first().and_then(|global| global.get(name)))
    }

    fn save(&mut self, record: VariableRecord) {
        if let Some(current) = self.scopes.last_mut() {
            current.insert(record.name.clone(), record);
        }
    }

    fn update_existing(&mut self, record: VariableRecord) -> bool {
        if let Some(local) = self.scopes.last_mut() {
            if local.contains_key(&record.name) {
                local.insert(record.name.clone(), record);
                return true;
            }
        }
        if self.scopes.len() > 1 {
            if let Some(global) = self.scopes.first_mut() {
                if global.contains_key(&record.name) {
                    global.insert(record.name.clone(), record);
                    return true;
                }
            }
        }
        false
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }
}
