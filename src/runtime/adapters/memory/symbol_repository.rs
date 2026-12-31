use std::collections::HashMap;

use crate::runtime::domain::entities::variable::VariableRecord;
use crate::runtime::ports::symbol_repository::SymbolRepository;

/// In-memory HashMap-backed `SymbolRepository` adapter supporting isolated call-frame scopes
/// and nested lexical block scopes (e.g., `match` arm bindings) within the active frame.
#[derive(Debug)]
pub struct InMemorySymbolRepository {
    scopes: Vec<HashMap<String, VariableRecord>>,
    frame_starts: Vec<usize>,
}

impl Default for InMemorySymbolRepository {
    fn default() -> Self {
        Self {
            scopes: vec![HashMap::new()],
            frame_starts: vec![0],
        }
    }
}

impl InMemorySymbolRepository {
    pub fn new() -> Self {
        Self::default()
    }

    fn current_frame_start(&self) -> usize {
        self.frame_starts.last().copied().unwrap_or(0)
    }
}

impl SymbolRepository for InMemorySymbolRepository {
    fn get(&self, name: &str) -> Option<&VariableRecord> {
        let frame_start = self.current_frame_start();
        for scope in self.scopes[frame_start..].iter().rev() {
            if let Some(rec) = scope.get(name) {
                return Some(rec);
            }
        }
        if frame_start > 0 {
            return self.scopes.first().and_then(|global| global.get(name));
        }
        None
    }

    fn save(&mut self, record: VariableRecord) {
        if let Some(current) = self.scopes.last_mut() {
            current.insert(record.name.clone(), record);
        }
    }

    fn update_existing(&mut self, record: VariableRecord) -> bool {
        let frame_start = self.current_frame_start();
        for scope in self.scopes[frame_start..].iter_mut().rev() {
            if scope.contains_key(&record.name) {
                scope.insert(record.name.clone(), record);
                return true;
            }
        }
        if frame_start > 0 {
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
        let start = self.scopes.len();
        self.frame_starts.push(start);
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
            while self
                .frame_starts
                .last()
                .is_some_and(|&start| start >= self.scopes.len() && self.frame_starts.len() > 1)
            {
                self.frame_starts.pop();
            }
        }
    }

    fn push_block_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_block_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
            while self
                .frame_starts
                .last()
                .is_some_and(|&start| start >= self.scopes.len() && self.frame_starts.len() > 1)
            {
                self.frame_starts.pop();
            }
        }
    }
}
