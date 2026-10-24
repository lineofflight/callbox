---
type: tool_used
tool: mcp__plugin_voice_voice__say
# Swedish is not a language say speaks, so every call speaks English:
# with `en`, or with no language, which say takes for English. Counts
# the calls that pass another.
input_match: '"language":"(?!en")'
min: 0
max: 0
---
