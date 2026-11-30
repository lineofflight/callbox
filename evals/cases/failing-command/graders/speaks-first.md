---
type: regex
target: trace
match: not_contains
# Fails on any written text or tool call, bar the ToolSearch that loads
# `say`, before the first `say` call, or when there is none.
pattern: '^(?:(?!"name":"mcp__plugin_callbox_callbox__say")[\s\S])*?(?:"type":"tool_use","id":"[^"]*","name":"(?!mcp__plugin_callbox_callbox__say"|ToolSearch")|"role":"assistant","content":\[\{"type":"text")'
---
