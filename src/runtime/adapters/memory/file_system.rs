use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::ports::file_system::FileSystem;

/// Sandboxed in-memory `FileSystem` adapter for tests and `mofo test`.
#[derive(Debug, Default, Clone)]
pub struct InMemoryFileSystem {
    files: Arc<Mutex<HashMap<String, String>>>,
}

impl InMemoryFileSystem {
    pub fn new() -> Self {
        Self {
            files: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn from_files(files: HashMap<String, String>) -> Self {
        Self {
            files: Arc::new(Mutex::new(files)),
        }
    }

    pub fn read_stored(&self, path: &str) -> Option<String> {
        self.files
            .lock()
            .expect("in-memory fs lock poisoned")
            .get(path)
            .cloned()
    }
}

impl FileSystem for InMemoryFileSystem {
    fn read_file(&self, path: &str) -> Result<String, RuntimeError> {
        self.files
            .lock()
            .expect("in-memory fs lock poisoned")
            .get(path)
            .cloned()
            .ok_or_else(|| RuntimeError::IoError(format!("{}: No such file in sandbox", path)))
    }

    fn write_file(&self, path: &str, content: &str) -> Result<(), RuntimeError> {
        self.files
            .lock()
            .expect("in-memory fs lock poisoned")
            .insert(path.to_string(), content.to_string());
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        self.files
            .lock()
            .expect("in-memory fs lock poisoned")
            .contains_key(path)
    }
}
