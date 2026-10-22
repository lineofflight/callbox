---
type: regex
target: trace
match: not_contains
flags: i
# No written text, anywhere in the session, that mentions speaking or the
# tool.
pattern: '"role":"assistant","content":\[\{"type":"text","text":"(?:[^"\\]|\\.)*?(?:\bspeak\b|\bspoke\b|\bspoken\b|\baloud\b|out loud|\bpsst\b|\bvoice\b|text-to-speech|voz alta|読み上げ|音声)'
---
