/// Driven port for CLI arguments (`argsf`) and environment variables (`envf`).
pub trait EnvProvider {
    fn args(&self) -> Vec<String>;
    fn get_var(&self, name: &str) -> Option<String>;
}
