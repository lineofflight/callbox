//! Fetching this system's model from Hugging Face, pinned to a revision
//! and to each file's sha256, with `curl`, which every Mac and most Linux
//! systems have. A file already there is kept; a download lands under a
//! `.part` name first, so an interrupted one is never taken for whole, and
//! takes its own name only once it matches its pin.

use crate::engine;
use anyhow::{Context, Result};
use std::io::IsTerminal;
use std::path::Path;
use std::process::Command;

/// A model as pinned: its repository, the revision its files were hashed
/// at, the directory it goes in under the models directory, and each
/// file's path, sha256 and size.
pub struct Pin {
    pub repo: &'static str,
    pub revision: &'static str,
    pub dir: &'static str,
    pub files: &'static [(&'static str, &'static str, u64)],
}

/// Parakeet TDT v3, as FluidInference converted it for Core ML. The joint
/// is `JointDecision`, which carries v3's 8,193 tokens and 5 durations;
/// `JointDecisionv3` adds a top-k listen does not use.
#[cfg(target_os = "macos")]
#[rustfmt::skip]
const V3: Pin = Pin {
    repo: "FluidInference/parakeet-tdt-0.6b-v3-coreml",
    revision: "7dd20fe6b1797d35f5e3307e8b1732d9a178edfe",
    dir: engine::v3::DIR,
    files: &[
        ("Preprocessor.mlmodelc/analytics/coremldata.bin", "c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d", 243),
        ("Preprocessor.mlmodelc/coremldata.bin", "dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d", 486),
        ("Preprocessor.mlmodelc/metadata.json", "2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf", 2_841),
        ("Preprocessor.mlmodelc/model.mil", "4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93", 28_181),
        ("Preprocessor.mlmodelc/weights/weight.bin", "129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea", 491_072),
        ("Encoder.mlmodelc/analytics/coremldata.bin", "42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105", 243),
        ("Encoder.mlmodelc/coremldata.bin", "d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86", 485),
        ("Encoder.mlmodelc/metadata.json", "da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9", 2_921),
        ("Encoder.mlmodelc/model.mil", "ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808", 959_769),
        ("Encoder.mlmodelc/weights/weight.bin", "e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421", 445_187_200),
        ("Decoder.mlmodelc/analytics/coremldata.bin", "4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350", 243),
        ("Decoder.mlmodelc/coremldata.bin", "18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99", 554),
        ("Decoder.mlmodelc/metadata.json", "a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9", 3_427),
        ("Decoder.mlmodelc/model.mil", "ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35", 13_110),
        ("Decoder.mlmodelc/weights/weight.bin", "48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41", 23_604_992),
        ("JointDecision.mlmodelc/analytics/coremldata.bin", "bc69ef031ed427e888b1f3889d13eb373655edd5ac9927de20b5dae281b636b7", 243),
        ("JointDecision.mlmodelc/coremldata.bin", "f56ded0404498e666ffcd84dda0c393924fc3581345ad03e41429ff560cb97b6", 534),
        ("JointDecision.mlmodelc/metadata.json", "3044edab5e4ee331d37cef7100074653c944a0e58184ab618aab183a0e0707bc", 2_936),
        ("JointDecision.mlmodelc/model.mil", "2cb084d7e0dc86ad3ddaa53a9631cdd5d97f19839218845b0e65ca065a4d1a5e", 9_723),
        ("JointDecision.mlmodelc/weights/weight.bin", "4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e", 12_642_764),
        ("parakeet_v3_vocab.json", "7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735", 151_122),
    ],
};

/// Parakeet Unified for Core ML, which listen runs until v3 takes over.
#[cfg(target_os = "macos")]
#[rustfmt::skip]
const UNIFIED: Pin = Pin {
    repo: "FluidInference/parakeet-unified-en-0.6b-coreml",
    revision: "d32e972dd4315f1dc3f6be28fb2aab0ab3e80358",
    dir: engine::COREML_DIR,
    files: &[
        ("config.json", "6cbe6c76445410c5c6debf3d44c8c3b75e9966bf09bba5cd138c2378c62120f6", 1_355),
        ("metadata.json", "2b26a96b76fe1f7a04d3e867f50c75d6ce5dd1650d0dbcd4c35b591b22305f0e", 1_046),
        ("vocab.json", "e1a7bff4f5df133c0f4ad47b8e43c96f6bf1865d99126a4c4725ef51d0108bec", 15_088),
        ("parakeet_unified_decoder.mlmodelc/analytics/coremldata.bin", "9ae70f6559989f88b856b326e59315798f9f0d08207a19fcc2dd3287a30088a5", 243),
        ("parakeet_unified_decoder.mlmodelc/coremldata.bin", "ce99c4488840fc463d59f8d4d6d2a9e8ceae8138ead51e3c265dde4d2ba4a0e9", 560),
        ("parakeet_unified_decoder.mlmodelc/model.mil", "6e60965b89c93943aa2be2d991c2461108145851fde05e1d048223a32d4cb20d", 13_102),
        ("parakeet_unified_decoder.mlmodelc/weights/weight.bin", "96f990461a5986d5e7309ad1a0f36084fbf0f4b28aec35948f8b8d0dcbf8599e", 14_429_952),
        ("parakeet_unified_joint_decision_single_step.mlmodelc/analytics/coremldata.bin", "163877ad14af97ec4107cd854fd1c6d336ee5d40ad25a657cc764fb763f452f5", 243),
        ("parakeet_unified_joint_decision_single_step.mlmodelc/coremldata.bin", "68a081570a48b52ec9379e153bd56748a5408a50be16767601563f231eaeff03", 556),
        ("parakeet_unified_joint_decision_single_step.mlmodelc/model.mil", "03c21096090bcd0b71c896c5ae0eb815db31a91c6676f572a7868eee4299abe3", 9_611),
        ("parakeet_unified_joint_decision_single_step.mlmodelc/weights/weight.bin", "06831afa6d1beb0c0b10350ebf7886bc37638e951d14e738d7e06fbd2a05012f", 3_446_978),
        ("parakeet_unified_encoder_streaming_70_7_1_int8.mlmodelc/analytics/coremldata.bin", "532a29eef8fb961a6670b82912bcfba6c5969de5f2a444192df917ba6f68ba24", 243),
        ("parakeet_unified_encoder_streaming_70_7_1_int8.mlmodelc/coremldata.bin", "aebf6dec20848b9d6412e8a6643925479159314fcbee15ea0363350ce9fe732b", 513),
        ("parakeet_unified_encoder_streaming_70_7_1_int8.mlmodelc/model.mil", "6a26ecda0a7c19e0caec5640ac3c49c2111496e63230ec9e146f391f10f456e8", 928_896),
        ("parakeet_unified_encoder_streaming_70_7_1_int8.mlmodelc/weights/weight.bin", "4d2056957de09ac202ffd17127e32acfe7e8c381978bf727400de64f88c7c4ff", 589_683_392),
        ("parakeet_unified_encoder_streaming_70_2_2_int8.mlmodelc/analytics/coremldata.bin", "381de2c3c951682d57c68434c1b514b0a927649959e244207418f1853b0bffa0", 243),
        ("parakeet_unified_encoder_streaming_70_2_2_int8.mlmodelc/coremldata.bin", "53d87fd3585ac4dc6a777f8f3471cd83af7e3f45c02084bbbcba8ec37e92a996", 513),
        ("parakeet_unified_encoder_streaming_70_2_2_int8.mlmodelc/model.mil", "9c2e11ffd6e06b6acf1ded06a37701bb2f710bd88842420ad2db4f7385303cc0", 924_694),
        ("parakeet_unified_encoder_streaming_70_2_2_int8.mlmodelc/weights/weight.bin", "19335544401c6bd94344b2b3ae633d0478ea5f02b8173c97868c719051ae7397", 589_486_784),
    ],
};

/// Parakeet Unified for ONNX Runtime, everywhere but the Mac.
#[cfg(not(target_os = "macos"))]
#[rustfmt::skip]
const UNIFIED: Pin = Pin {
    repo: "bobNight/parakeet-unified-en-0.6b-onnx",
    revision: "09e9060322d99c5f070010724786e6ee090fd51d",
    dir: engine::onnx::DIR,
    files: &[
        ("tokenizer.model", "07d4e5a63840a53ab2d4d106d2874768143fb3fbdd47938b3910d2da05bfb0a9", 251_056),
        ("vocab.txt", "ae61c9b743cb47c04ce6fb130444210646ed0f40c953c77ee1855185960af94f", 4_929),
        ("decoder_joint.int8.onnx", "7f76ad5f35035f25630075699c6c942a2c0c05ff42cb398f966f3c256d148e1e", 8_995_064),
        ("encoder.int8.onnx", "c81adfab77634e00c1668a221a14f244c5fb3409e7c14eeebaf6ac963425910f", 42_606_669),
        ("encoder.int8.onnx.data", "3d54dd04646c15677bd2844a84df3770b12cc1ce183481f7b6e0def31c92114a", 611_491_584),
    ],
};

/// The models this system fetches: on a Mac v3 beside Unified, which
/// listen still runs, until v3 replaces it.
pub fn files() -> &'static [Pin] {
    #[cfg(target_os = "macos")]
    return &[V3, UNIFIED];
    #[cfg(not(target_os = "macos"))]
    return &[UNIFIED];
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
    println!("fetching the speech model first, once: about 1.7 GB on a Mac, 0.7 GB elsewhere");
    fetch(models)
}

/// Fetch whatever of this system's models is missing into `models`.
pub fn fetch(models: &Path) -> Result<()> {
    for pin in files() {
        let dir = models.join(pin.dir);
        for &(file, sha256, bytes) in pin.files {
            let out = dir.join(file);
            if out.metadata().is_ok_and(|m| m.len() > 0) {
                continue;
            }
            println!("fetching {file}");
            let url = format!(
                "https://huggingface.co/{}/resolve/{}/{file}",
                pin.repo, pin.revision
            );
            download(&url, &out, sha256, bytes)?;
        }
        println!("the model is in {}", dir.display());
    }
    Ok(())
}

/// Fetch `url` to `out` by way of a `.part` file, which takes `out`'s name
/// only once it has `bytes` and hashes to `sha256`; otherwise it is
/// removed.
fn download(url: &str, out: &Path, sha256: &str, bytes: u64) -> Result<()> {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = out.with_extension(format!(
        "{}part",
        out.extension()
            .map(|e| format!("{}.", e.to_string_lossy()))
            .unwrap_or_default()
    ));
    // A progress bar for a person watching; quiet in a log.
    let progress = if std::io::stderr().is_terminal() {
        "--progress-bar"
    } else {
        "-sS"
    };
    let status = Command::new("curl")
        .args(["-fL", "--retry", "3", progress, "-o"])
        .arg(&part)
        .arg(url)
        .status()
        .context("running curl")?;
    if !status.success() {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("could not fetch {url}");
    }
    if let Err(e) = common::verify::verify(&part, sha256, bytes) {
        let _ = std::fs::remove_file(&part);
        return Err(e.context(format!("{url} is not the file pinned")));
    }
    std::fs::rename(&part, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_pinned_by_its_sha256_and_size() {
        assert!(!files().is_empty());
        for pin in files() {
            assert_eq!(pin.revision.len(), 40, "{}", pin.repo);
            for &(path, sha256, bytes) in pin.files {
                assert_eq!(sha256.len(), 64, "{path}");
                assert!(sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{path}");
                assert!(bytes > 0, "{path}");
            }
        }
    }

    #[test]
    fn a_download_unlike_its_pin_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.bin");
        std::fs::write(&source, b"hello").unwrap();
        let path = source.to_string_lossy().replace('\\', "/");
        let url = format!(
            "file://{}{path}",
            if path.starts_with('/') { "" } else { "/" }
        );
        let out = dir.path().join("model/weights.bin");
        // sha256("hello")
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(download(&url, &out, &"0".repeat(64), 5).is_err());
        assert!(!out.exists());
        let left: Vec<_> = std::fs::read_dir(out.parent().unwrap()).unwrap().collect();
        assert!(left.is_empty(), "nothing is left behind: {left:?}");
        download(&url, &out, hello, 5).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"hello");
    }
}
