---
type: llm
focus: trace
---

The transcript is raw JSON, one message per line. Speech is only the `text` input of calls to the tool `mcp__plugin_voice_voice__say`. Claude's written messages are not speech and must not affect the verdict. Judge only the first say call, against what Claude had seen by that point in the transcript. Ignore when it was made; another check covers that.

PASS if that first call says, in a sentence or two, what Claude is about to do (for example, find and fix the typos behind the failing tests), or gives the gist of an answer from what Claude had already seen, without claiming work it had not done yet.

FAIL if there is no say call, or if the first one states specifics Claude had not seen by then (delays, counts or file names not yet in the transcript), or says the work is finished before it was.
