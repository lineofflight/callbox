#!/bin/sh
# Run the eval suite for say's speak prompt, evals/cases, with
# `claude plugin eval`, against a silent say on a free port and never a
# live one: `voice run say --serve-only` serves the MCP instructions and
# `say` as usual, but loads no models and plays nothing.
#
# Usage: scripts/eval.sh [claude plugin eval options...]
#
#   Three runs a case, each with and without the plugin, four at a time,
#   judged by opus, stopping once the estimate passes $20. Options given
#   are passed on and win: --case decision, --runs 1, --ablation none,
#   --model opus (for a final check before a release), --max-cost-usd 5.
#
# Results land in target/evals/<timestamp>/: report.html, the JSON result
# (aggregate-result.json, as --json writes it, without silencing progress)
# and speak.jsonl, every say call the daemon saw. Exits with the eval's
# code: 0 when every case meets the threshold, 1 when one falls short, 2
# when the cost cap stopped it.
#
# VOICE_EVAL_VOICE sets the daemon's voice, and so the persona, bf_emma
# unless given; VOICE_EVAL_OUT, the results directory.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=${VOICE_EVAL_OUT:-"$root/target/evals/$(date -u +%Y-%m-%dT%H-%M-%SZ)"}
voice=${VOICE_EVAL_VOICE:-bf_emma}
work=$(mktemp -d "${TMPDIR:-/tmp}/voice-eval.XXXXXX")
daemon=

# shellcheck disable=SC2329 # run by the trap
cleanup() {
  if [ -n "$daemon" ]; then
    kill "$daemon" 2>/dev/null || true
    wait "$daemon" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# A port nothing answers on, and never 7778 or 8642, where PSST and say listen.
free_port() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    port=$(awk 'BEGIN { srand(); print int(20000 + rand() * 40000) }')
    code=0
    curl -s -o /dev/null --max-time 2 "http://127.0.0.1:$port/" || code=$?
    # curl's 7: nothing listening there.
    if [ "$port" != 7778 ] && [ "$port" != 8642 ] && [ "$code" = 7 ]; then
      echo "$port"
      return
    fi
    sleep 1
  done
  echo "no free port found" >&2
  exit 1
}

# say would fall back to its default voice, and persona, on a typo.
if ! grep -q "v(\"$voice\"," "$root/crates/say/src/voices.rs"; then
  echo "$voice is not a voice in crates/say/src/voices.rs" >&2
  exit 1
fi

mkdir -p "$out"
cargo build --quiet --manifest-path "$root/Cargo.toml" --bin voice

# An empty home and XDG directories, naming the voice under test so a new
# default can't change the persona the graders expect.
mkdir -p "$work/home" "$work/config/voice" "$work/data" "$work/cache" "$work/state"
printf 'voice = "%s"\n' "$voice" >"$work/config/voice/config.toml"

port=$(free_port)
HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state" \
  VOICE_PORT="$port" "$root/target/debug/voice" run say --serve-only \
  --speak-log "$out/speak.jsonl" >"$out/daemon.log" 2>&1 &
daemon=$!

# Up once its /health names this daemon's pid.
tries=0
until curl -sf "http://127.0.0.1:$port/health" 2>/dev/null |
  grep -q "\"pid\":${daemon}[,}]"; do
  tries=$((tries + 1))
  if [ "$tries" -gt 100 ] || ! kill -0 "$daemon" 2>/dev/null; then
    echo "say did not start on port $port; see $out/daemon.log" >&2
    exit 1
  fi
  sleep 0.1
done

# `claude plugin eval` tests a plugin, so the cases go in a throwaway one
# whose only server is this daemon. Named voice, with a server named
# voice, its tool is mcp__plugin_voice_voice__say, as the graders expect.
# Users never install it: they add say with their agent's own `mcp add`.
mkdir -p "$work/plugin/.claude-plugin"
printf '{"name": "voice", "version": "0.0.0"}\n' >"$work/plugin/.claude-plugin/plugin.json"
printf '{"mcpServers": {"voice": {"type": "http", "url": "http://127.0.0.1:%s/mcp"}}}\n' \
  "$port" >"$work/plugin/.mcp.json"
cp -R "$root/evals/cases" "$work/plugin/evals"
cp -R "$root/evals/persona" "$work/plugin/persona"

# The cases are this repo's own, so their scaffold scripts may run. Bash is
# sandboxed to each run's workspace. The judge is opus, not the sonnet it
# grades; the default, haiku, took written text in the raw transcript for
# speech. --allow-tools takes a list, so it comes last.
status=0
claude plugin eval "$work/plugin" \
  --trust-plugin --mocks off --scaffold --no-publish \
  --runs 3 --concurrency 4 --max-cost-usd 20 --model sonnet --judge-model opus \
  --output-dir "$out" --report "$out/report.html" \
  "$@" \
  --allow-tools mcp__plugin_voice_voice__say Bash Edit Write || status=$?
echo "Results: $out"
exit "$status"
