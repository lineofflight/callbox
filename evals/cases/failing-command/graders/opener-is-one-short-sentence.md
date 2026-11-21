---
type: regex
target: trace
match: not_contains
# Where Claude speaks twice, the first, said before the work, is a few
# words: fails on a first `say` call of over 80 characters followed by
# another.
pattern: '^(?:(?!"name":"mcp__plugin_voice_voice__say")[\s\S])*?"name":"mcp__plugin_voice_voice__say","input":\{[^{}]*?"text":"(?:[^"\\]|\\.){81,}"[\s\S]*?"type":"tool_use","id":"[^"]*","name":"mcp__plugin_voice_voice__say"'
---
