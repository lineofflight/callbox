---
type: regex
target: trace
match: not_contains
# Where Claude speaks twice, the first, said before the work, is one
# short sentence: fails on a first `say` call of over 70 characters
# followed by another.
pattern: '^(?:(?!"name":"mcp__plugin_callbox_callbox__say")[\s\S])*?"name":"mcp__plugin_callbox_callbox__say","input":\{[^{}]*?"text":"(?:[^"\\]|\\.){71,}"[\s\S]*?"type":"tool_use","id":"[^"]*","name":"mcp__plugin_callbox_callbox__say"'
---
