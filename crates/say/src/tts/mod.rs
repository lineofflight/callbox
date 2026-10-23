use anyhow::Result;
use ort::environment::Environment;

pub mod ipa;
pub mod numbers;
pub mod pocket;
pub mod sentences;

/// The ONNX Runtime environment every session is built in: the
/// process's one, which listen's model shares off the Mac.
pub fn environment() -> Result<Environment> {
    common::onnx::environment()
}
