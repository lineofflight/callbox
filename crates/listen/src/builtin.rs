//! The built-in vocabulary: names of products and tools people say that
//! Parakeet Ultra writes wrong. Each is a term alone, which the recogniser
//! takes only where the audio says so (`engine::bias`), after every term
//! of the user's (`Vocabulary::and_built_in`).
//!
//! From 162 such names among the words of Hacker News titles, September
//! 2025 to August 2026: those in 25 titles or more that Ultra got wrong,
//! that being listed put right more often than not, and that sound like no
//! ordinary word. So no SQLite (suite), rsync (resync), Immich (image) or
//! Unitree (unitary), and no Supabase, Ollama or Qwen, which the audio
//! does not bring back. say's `tests/builtin.rs` measures them.

/// The names, the most posted first.
pub const TERMS: &[&str] = &[
    "DeepSeek",
    "Polymarket",
    "Vercel",
    "DeepMind",
    "tmux",
    "FFmpeg",
    "NixOS",
    "SwiftUI",
    "GrapheneOS",
    "Atlassian",
    "OCaml",
    "NotebookLM",
    "ByteDance",
    "Nemotron",
    "RocksDB",
    "MinIO",
    "gRPC",
    "Valkey",
    "Protobuf",
    "DynamoDB",
    "CachyOS",
    "Heroku",
    "Netlify",
    "HubSpot",
    "Dependabot",
    "KiCad",
    "PlanetScale",
    "ngrok",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::bias::TERMS as RESCORED;
    use crate::vocabulary::Vocabulary;

    /// Each once, and few enough to leave the user's terms half of those
    /// the recogniser rescores.
    #[test]
    fn the_names_are_listed_once_and_leave_room() {
        assert_eq!(
            Vocabulary::default().and_built_in(TERMS).terms(),
            TERMS,
            "a name listed twice"
        );
        assert!(TERMS.len() <= RESCORED / 2, "{}", TERMS.len());
    }
}
