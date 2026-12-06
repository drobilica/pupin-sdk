//! Private Linux runtime directory for framebuffer and keyboard simulation.

use std::path::PathBuf;

pub const ENV: &str = "PUPIN_SIM_DIR";

pub fn dir() -> Option<PathBuf> {
    std::env::var_os(ENV).filter(|dir| !dir.is_empty()).map(PathBuf::from)
}
