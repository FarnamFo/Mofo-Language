use std::collections::HashMap;

use crate::runtime::adapters::memory::env_provider::InMemoryEnvProvider;
use crate::runtime::adapters::memory::file_system::InMemoryFileSystem;
use crate::runtime::adapters::memory::input_reader::InMemoryInputReader;
use crate::runtime::adapters::memory::output_writer::{BufferOutputWriter, OutputBuffer};
use crate::runtime::adapters::memory::symbol_repository::InMemorySymbolRepository;
use crate::runtime::adapters::stdio::input_reader::StdinInputReader;
use crate::runtime::adapters::stdio::output_writer::StdoutOutputWriter;
use crate::runtime::adapters::system::{FsFileSystem, OsEnv};
use crate::runtime::services::execution_service::ExecutionService;

/// Builds an `ExecutionService` wired to real stdio, filesystem, and OS environment.
pub fn build_execution_service() -> ExecutionService {
    build_execution_service_with_args(Vec::new())
}

/// Builds an `ExecutionService` wired to real stdio, filesystem, OS env, and script CLI arguments.
pub fn build_execution_service_with_args(args: Vec<String>) -> ExecutionService {
    ExecutionService::new(
        Box::new(InMemorySymbolRepository::new()),
        Box::new(StdoutOutputWriter::new()),
        Box::new(StdinInputReader::new()),
        Box::new(FsFileSystem::new()),
        Box::new(OsEnv::new(args)),
    )
}

/// Builds a CLI `ExecutionService` capturing stdout into `OutputBuffer` while keeping real FS/OS env (`mofo --json`).
pub fn build_buffered_cli_execution_service(args: Vec<String>) -> (ExecutionService, OutputBuffer) {
    let buffer = OutputBuffer::new();
    let service = ExecutionService::new(
        Box::new(InMemorySymbolRepository::new()),
        Box::new(BufferOutputWriter::new(buffer.clone())),
        Box::new(StdinInputReader::new()),
        Box::new(FsFileSystem::new()),
        Box::new(OsEnv::new(args)),
    );
    (service, buffer)
}

/// Builds an isolated sandboxed `ExecutionService` with captured output and in-memory FS/Env (`mofo test` / tests).
pub fn build_buffered_execution_service() -> (ExecutionService, OutputBuffer) {
    build_buffered_execution_service_with_input(Vec::new())
}

/// Builds a sandboxed `ExecutionService` with captured output and pre-seeded input lines (for tests).
pub fn build_buffered_execution_service_with_input(
    inputs: Vec<String>,
) -> (ExecutionService, OutputBuffer) {
    let (service, buffer, _) = build_buffered_execution_service_with_env_fs(
        inputs,
        InMemoryFileSystem::new(),
        InMemoryEnvProvider::new(Vec::new(), HashMap::new()),
    );
    (service, buffer)
}

/// Builds a fully injectable sandboxed `ExecutionService` with custom input, in-memory FS, and in-memory Env.
pub fn build_buffered_execution_service_with_env_fs(
    inputs: Vec<String>,
    fs: InMemoryFileSystem,
    env: InMemoryEnvProvider,
) -> (ExecutionService, OutputBuffer, InMemoryFileSystem) {
    let buffer = OutputBuffer::new();
    let fs_handle = fs.clone();
    let service = ExecutionService::new(
        Box::new(InMemorySymbolRepository::new()),
        Box::new(BufferOutputWriter::new(buffer.clone())),
        Box::new(InMemoryInputReader::new(inputs)),
        Box::new(fs),
        Box::new(env),
    );
    (service, buffer, fs_handle)
}
