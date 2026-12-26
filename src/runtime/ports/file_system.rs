use crate::runtime::domain::exceptions::runtime_error::RuntimeError;

/// Driven port for filesystem I/O operations (`readf`, `writef`, `existsf`).
pub trait FileSystem {
    fn read_file(&self, path: &str) -> Result<String, RuntimeError>;
    fn write_file(&self, path: &str, content: &str) -> Result<(), RuntimeError>;
    fn exists(&self, path: &str) -> bool;
}
