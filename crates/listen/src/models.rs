//! Fetching this system's model from Hugging Face, pinned to a revision,
//! with `curl`, which every Mac and most Linux systems have. A file already
//! there is kept; a download lands under a `.part` name first, so an
//! interrupted one is never taken for whole.

use crate::engine;
use anyhow::{Context, Result};
use std::io::IsTerminal;
use std::path::Path;
use std::process::Command;

/// The repository, its revision, and the files to fetch.
#[cfg(target_os = "macos")]
fn files() -> (&'static str, &'static str, Vec<String>) {
    let mut files: Vec<String> = ["config.json", "metadata.json", "vocab.json"]
        .map(String::from)
        .to_vec();
    for model in [
        "parakeet_unified_decoder",
        "parakeet_unified_joint_decision_single_step",
        "parakeet_unified_encoder_streaming_70_7_1_int8",
        "parakeet_unified_encoder_streaming_70_2_2_int8",
    ] {
        for part in [
            "analytics/coremldata.bin",
            "coremldata.bin",
            "model.mil",
            "weights/weight.bin",
        ] {
            files.push(format!("{model}.mlmodelc/{part}"));
        }
    }
    (
        "FluidInference/parakeet-unified-en-0.6b-coreml",
        "d32e972dd4315f1dc3f6be28fb2aab0ab3e80358",
        files,
    )
}

#[cfg(not(target_os = "macos"))]
fn files() -> (&'static str, &'static str, Vec<String>) {
    (
        "bobNight/parakeet-unified-en-0.6b-onnx",
        "09e9060322d99c5f070010724786e6ee090fd51d",
        [
            "tokenizer.model",
            "vocab.txt",
            "decoder_joint.int8.onnx",
            "encoder.int8.onnx",
            "encoder.int8.onnx.data",
        ]
        .map(String::from)
        .to_vec(),
    )
}

/// Whether this system's model is whole in `models`.
pub fn present(models: &Path) -> bool {
    let (dir, marker) = engine::MODEL;
    models.join(dir).join(marker).exists()
}

/// Fetch the model unless it is already whole: listen can't run without
/// it.
pub fn ensure(models: &Path) -> Result<()> {
    if present(models) {
        return Ok(());
    }
    println!("fetching the speech model first, once: about 1.2 GB on a Mac, 0.7 GB elsewhere");
    fetch(models)
}

/// Fetch whatever of this system's model is missing into `models`.
pub fn fetch(models: &Path) -> Result<()> {
    let (repo, revision, files) = files();
    let dir = models.join(engine::MODEL.0);
    for file in files {
        let out = dir.join(&file);
        if out.metadata().is_ok_and(|m| m.len() > 0) {
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part = out.with_extension(format!(
            "{}part",
            out.extension()
                .map(|e| format!("{}.", e.to_string_lossy()))
                .unwrap_or_default()
        ));
        println!("fetching {file}");
        let url = format!("https://huggingface.co/{repo}/resolve/{revision}/{file}");
        // A progress bar for a person watching; quiet in a log.
        let progress = if std::io::stderr().is_terminal() {
            "--progress-bar"
        } else {
            "-sS"
        };
        let status = Command::new("curl")
            .args(["-fL", "--retry", "3", progress, "-o"])
            .arg(&part)
            .arg(&url)
            .status()
            .context("running curl")?;
        if !status.success() {
            let _ = std::fs::remove_file(&part);
            anyhow::bail!("could not fetch {url}");
        }
        std::fs::rename(&part, &out)?;
    }
    println!("the model is in {}", dir.display());
    Ok(())
}
