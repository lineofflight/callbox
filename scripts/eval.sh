#!/bin/sh
# Run the eval of say's speak prompt, evals/cases, with `claude plugin
# eval`, against a silent speech on a free port and never a live one: `callbox
# run speech --serve-only` serves the MCP instructions and `say` as usual,
# but loads no models and plays nothing.
#
# Usage: scripts/eval.sh [claude plugin eval options...]
#
#   Three runs with the plugin, judged by opus. Options given are passed
#   on and win: --runs 1, --model opus (for a final check before a
#   release).
#
# Results land in target/evals/<timestamp>/: report.html, the JSON result
# (aggregate-result.json, as --json writes it, without silencing progress)
# and speak.jsonl, every say call the daemon saw. Exits with the eval's
# code: 0 when the case meets the threshold, 1 when it falls short.
#
# CALLBOX_EVAL_OUT sets the results directory.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=${CALLBOX_EVAL_OUT:-"$root/target/evals/$(date -u +%Y-%m-%dT%H-%M-%SZ)"}
work=$(mktemp -d "${TMPDIR:-/tmp}/callbox-eval.XXXXXX")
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

# A port nothing answers on, and never 7778 or 8642, where PSST and speech listen.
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

mkdir -p "$out"
cargo build --quiet --manifest-path "$root/Cargo.toml" --bin callbox

# An empty home and XDG directories, so nothing of the user's is read.
mkdir -p "$work/home" "$work/config" "$work/data" "$work/cache" "$work/state"

port=$(free_port)
HOME="$work/home" XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
  XDG_CACHE_HOME="$work/cache" XDG_STATE_HOME="$work/state" \
  CALLBOX_PORT="$port" "$root/target/debug/callbox" run speech --serve-only \
  --speak-log "$out/speak.jsonl" >"$out/daemon.log" 2>&1 &
daemon=$!

# Up once its /health names this daemon's pid.
tries=0
until curl -sf "http://127.0.0.1:$port/health" 2>/dev/null |
  grep -q "\"pid\":${daemon}[,}]"; do
  tries=$((tries + 1))
  if [ "$tries" -gt 100 ] || ! kill -0 "$daemon" 2>/dev/null; then
    echo "speech did not start on port $port; see $out/daemon.log" >&2
    exit 1
  fi
  sleep 0.1
done

# `claude plugin eval` tests a plugin, so the case goes in a throwaway one
# whose only server is this daemon. Named callbox, with a server named
# callbox, its tool is mcp__plugin_callbox_callbox__say, as the graders expect.
# Users never install it: they add callbox with their agent's own `mcp add`.
mkdir -p "$work/plugin/.claude-plugin"
printf '{"name": "callbox", "version": "0.0.0"}\n' >"$work/plugin/.claude-plugin/plugin.json"
printf '{"mcpServers": {"callbox": {"type": "http", "url": "http://127.0.0.1:%s/mcp"}}}\n' \
  "$port" >"$work/plugin/.mcp.json"
cp -R "$root/evals/cases" "$work/plugin/evals"

# The case is this repo's own, so its scaffold script may run. Bash is
# sandboxed to each run's workspace. The judge is opus, not the sonnet it
# grades; the default, haiku, took written text in the raw transcript for
# speech. --allow-tools takes a list, so it comes last.
status=0
claude plugin eval "$work/plugin" \
  --trust-plugin --mocks off --scaffold --no-publish \
  --runs 3 --concurrency 3 --ablation none --model sonnet --judge-model opus \
  --output-dir "$out" --report "$out/report.html" \
  "$@" \
  --allow-tools mcp__plugin_callbox_callbox__say Bash Edit Write || status=$?
echo "Results: $out"
exit "$status"
