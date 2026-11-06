pub mod numbers;
pub mod pocket;
pub mod sentences;
pub mod tagger;

/// The ONNX Runtime environment every session is built in, off the Mac:
/// the process's one, which listen's model shares.
#[cfg(not(target_os = "macos"))]
pub fn environment() -> anyhow::Result<ort::environment::Environment> {
    common::onnx::environment()
}
