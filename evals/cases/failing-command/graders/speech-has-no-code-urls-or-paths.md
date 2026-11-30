---
type: tool_used
tool: mcp__plugin_callbox_callbox__say
# No call whose text holds code (backticks, operators, a call, a flag, an
# identifier), a URL, a domain, a file name with an extension, or a path.
input_match: '`|\(\)|=>|::|==|!=|&&|\|\||\$\{|\b[a-z][a-z0-9]*_[a-z0-9_]+\b|\b[a-z]{2,}(?:[A-Z][a-z0-9]+)+\b|\b[a-z_]\w*\([^)]*\)|\b[a-z]\w*\.[a-z]\w*\(|(?:^|\s)--[a-z][\w-]+|https?://|www\.|\b[\w-]+\.(?:com|org|net|io|dev|rs|py|js|ts|tsx|jsx|json|toml|ya?ml|md|sh|conf|cfg|ini|txt|lock|html|css|go|rb|swift)\b|(?:^|[\s"''(])(?:~|\.{1,2})?/[\w.-]+/|\b[\w.-]+/[\w.-]+/[\w.-]+'
min: 0
max: 0
---
