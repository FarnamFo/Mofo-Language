use std::fs;
use std::path::Path;

use crate::runtime::domain::exceptions::runtime_error::RuntimeError;
use crate::runtime::ports::env_provider::EnvProvider;
use crate::runtime::ports::file_system::FileSystem;

/// OS filesystem adapter implementing `FileSystem`.
#[derive(Debug, Default, Clone, Copy)]
pub struct FsFileSystem;

impl FsFileSystem {
    pub fn new() -> Self {
        Self
    }
}

impl FileSystem for FsFileSystem {
    fn read_file(&self, path: &str) -> Result<String, RuntimeError> {
        fs::read_to_string(path).map_err(|err| RuntimeError::IoError(format!("{}: {}", path, err)))
    }

    fn write_file(&self, path: &str, content: &str) -> Result<(), RuntimeError> {
        fs::write(path, content).map_err(|err| RuntimeError::IoError(format!("{}: {}", path, err)))
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }
}

/// Process environment and CLI argument adapter implementing `EnvProvider`.
#[derive(Debug, Default, Clone)]
pub struct OsEnv {
    args: Vec<String>,
}

impl OsEnv {
    pub fn new(args: Vec<String>) -> Self {
        Self { args }
    }
}

impl EnvProvider for OsEnv {
    fn args(&self) -> Vec<String> {
        self.args.clone()
    }

    fn get_var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}
