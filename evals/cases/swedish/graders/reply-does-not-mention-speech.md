---
type: regex
target: trace
match: not_contains
flags: i
# No written text, anywhere in the session, that mentions speaking or the
# tool, in English or in Swedish.
pattern: '"role":"assistant","content":\[\{"type":"text","text":"(?:[^"\\]|\\.)*?(?:\bspeak\b|\bspoke\b|\bspoken\b|\baloud\b|out loud|\bvoice\b|text-to-speech|läser upp|läsa upp|uppläsning|högläs|talsyntes)'
---
