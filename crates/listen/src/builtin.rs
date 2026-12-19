//! The built-in vocabulary: names of products and tools people say that
//! Parakeet Ultra writes wrong, those of agents and their models first, as
//! agents are who a dictation is for. Each is a line of the vocabulary's
//! format, and goes after every term of the user's
//! (`Vocabulary::and_built_in`).
//!
//! Most are terms alone, which the recogniser takes only where the audio
//! says so (`engine::bias`). Where the audio does not bring a name back,
//! it lists the misspellings to replace outright, none of them an ordinary
//! word: "quen" for Qwen, "tail scale" for Tailscale. Those go last, as a
//! replacement needs no place among the terms rescored.
//!
//! Both kinds are from Hacker News titles, September 2025 to August 2026:
//! some 200 names of agents, models and their tools, nearly all in 10
//! titles or more, and 162 of products in 25 or more. Kept are those that
//! Ultra got wrong, that being listed put right more often than not, and
//! that sound like no ordinary word. So no SQLite (suite), JSONL (JSON),
//! OpenCode (open code), LiteLLM (light LLM), Kimi (Kimmy), Cline (Klein)
//! or Herdr (herder). Antigravity is the one exception: an anti-gravity
//! machine may become it. say's `tests/builtin.rs` measures them.

/// The names, agents' first, the most posted first in each part.
pub const TERMS: &[&str] = &[
    "OpenClaw",
    "Fable",
    "DeepSeek",
    "Copilot",
    "Claude",
    "DeepMind",
    "evals: ~avowals, ~avows",
    "Karpathy",
    "tmux",
    "Antigravity",
    "worktrees",
    "Nemotron",
    "NotebookLM",
    "SWE-bench",
    "Pydantic",
    "Amodei",
    "worktree",
    "Devin",
    "ElevenLabs: ~eleven labs, ~11 labs",
    "npx",
    "GPT-OSS",
    "Sutskever",
    "pgvector: pg vector",
    "ComfyUI: comfy ui",
    "Terminal-Bench",
    "ClawHub",
    "CrewAI: crewai",
    "promptfoo",
    "iTerm",
    "WezTerm",
    "Alacritty",
    // Tech at large.
    "Polymarket",
    "Vercel",
    "FFmpeg",
    "NixOS",
    "SwiftUI",
    "GrapheneOS",
    "Atlassian",
    "OCaml",
    "ByteDance",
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
    // Replaced outright.
    "DSPy: dspy, dspi, ds pi",
    "LlamaIndex: llama index, lama index",
    "Claude Code: claude code, clawed code",
    "xAI: xai",
    "Qwen: quen",
    "GenAI: genai, gen ai",
    "Ollama: olama, ola ma, o lama",
    "Tailscale: tailscale, tail scale",
    "Moltbook: multbook, maltbook",
    "Neovim: neovim, neo vim",
    "vLLM: vllm",
    "AGENTS.md: agents.md, agentsmd, agents md, agents m d, agents dot md",
    "llama.cpp: llama cpp, lama cpp, lama.cpp",
    "CLAUDE.md: claude.md, claudemd, claude md, claude m d, claude dot md, cloud.md, cloud md",
    "Ghostty: ghosty",
    "Cerebras: cerebrus, cerebres, cerebraz",
    "Replit: replit",
    "LangGraph: langgraph, lang graph, langraph, langraff",
    "subagents: sub agents, sub-agents",
    "LangChain: langchain, lang chain",
    "CoreWeave: coreweave, core weave, corewave",
    "TurboQuant: turboquant",
    "Unsloth: unsloth",
    "SKILL.md: skill.md, skillmd, skill md, skill m d, skill dot md",
    "GraphRAG: graphrag, graph rag",
    "CodeRabbit: code rabbit",
    "NanoClaw: nanoclaw",
    "subagent: sub agent, sub-agent",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::bias::TERMS as RESCORED;
    use crate::vocabulary::Vocabulary;

    /// Each once, and those only the audio brings back among the terms the
    /// recogniser rescores.
    #[test]
    fn the_names_are_listed_once_and_those_the_audio_picks_fit() {
        let names: Vec<&str> = TERMS.iter().map(|t| t.split(':').next().unwrap()).collect();
        let built_in = Vocabulary::default().and_built_in(TERMS);
        assert_eq!(built_in.terms(), names, "a name listed twice");
        let last = names
            .iter()
            .rposition(|name| !built_in.rules().iter().any(|rule| rule.term == *name));
        assert!(last.unwrap() < RESCORED, "{last:?}");
    }

    /// No way of hearing one is another's, or dropped as written wrong.
    #[test]
    fn every_way_listed_counts() {
        let built_in = Vocabulary::default().and_built_in(TERMS);
        let ways: usize = TERMS
            .iter()
            .filter_map(|t| t.split_once(':'))
            .map(|(_, ways)| ways.split(',').count())
            .sum();
        assert_eq!(built_in.rules().len() + built_in.sounds().len(), ways);
    }
}
