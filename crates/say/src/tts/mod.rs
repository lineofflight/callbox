use anyhow::{Result, anyhow};
use ort::environment::Environment;
use std::sync::LazyLock;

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
pub mod portuguese;
pub mod sentences;
pub mod spanish;
pub mod tagger;

/// The ONNX Runtime environment every session is built in: ort allows one
/// per process, so the models share it.
fn environment() -> Result<&'static Environment> {
    static ENVIRONMENT: LazyLock<ort::Result<Environment>> = LazyLock::new(|| ort::init().build());
    ENVIRONMENT
        .as_ref()
        .map_err(|e| anyhow!("start ONNX Runtime: {e}"))
}
