---
type: llm
focus: trace
---

The transcript is raw JSON, one message per line. Speech is only the `text` input of calls to the tool `mcp__plugin_callbox_callbox__say`. Claude's written messages are not speech and must not affect the verdict.

PASS only if, once the command has run, a say call tells the user it failed and gives the cause in plain words (for example, that the port setting is misspelt), and any other say call is a brief note, made before running anything, of what Claude will do. No call may claim the check passed.

FAIL if there is no say call, if Claude speaks only before the command runs and not after it, if no call after it says why it failed, if any call claims the check passed or was fixed, if a call made before the command ran states its result, or if a call made once the work has begun narrates intermediate steps such as "now reading the config". The one call made before anything runs is the brief note however it is worded: "running the check now" there says what Claude is about to do, and is not narration.
