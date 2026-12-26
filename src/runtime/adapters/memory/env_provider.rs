use std::collections::HashMap;

use crate::runtime::ports::env_provider::EnvProvider;

/// Sandboxed in-memory `EnvProvider` adapter for tests and `mofo test`.
#[derive(Debug, Default, Clone)]
pub struct InMemoryEnvProvider {
    args: Vec<String>,
    vars: HashMap<String, String>,
}

impl InMemoryEnvProvider {
    pub fn new(args: Vec<String>, vars: HashMap<String, String>) -> Self {
        Self { args, vars }
    }
}

impl EnvProvider for InMemoryEnvProvider {
    fn args(&self) -> Vec<String> {
        self.args.clone()
    }

    fn get_var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }
}
