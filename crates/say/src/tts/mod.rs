use anyhow::Result;
use ort::environment::Environment;

#[cfg(target_os = "macos")]
pub mod coreml;
pub mod fallback;
pub mod french;
pub mod g2p;
pub mod hindi;
pub mod ipa;
pub mod italian;
pub mod japanese;
pub mod kokoro;
pub mod lexicon;
pub mod multilingual;
pub mod normalize;
pub mod numbers;
pub mod pocket;
pub mod portuguese;
pub mod sentences;
pub mod spanish;
pub mod tagger;

/// The ONNX Runtime environment every session is built in: the
/// process's one, which listen's model shares off the Mac.
pub fn environment() -> Result<Environment> {
    common::onnx::environment()
}
