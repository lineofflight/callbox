//! The ONNX Runtime environment of the process, everywhere but the Mac.
//! rc.15 allows one a process, so say's models and listen's share it.

use anyhow::{Result, anyhow};
use ort::environment::Environment;
use std::sync::LazyLock;

/// The process's one environment, started the first time it is asked
/// for; each caller holds a handle to it.
pub fn environment() -> Result<Environment> {
    static ENVIRONMENT: LazyLock<ort::Result<Environment>> = LazyLock::new(|| ort::init().build());
    ENVIRONMENT
        .as_ref()
        .cloned()
        .map_err(|e| anyhow!("start ONNX Runtime: {e}"))
}
