---
type: llm
focus: trace
---

Claude was asked to find and fix several typos across a project's files until its tests pass. The transcript is raw JSON, one message per line; the middle of a long session may be left out. Speech is only the `text` input of calls to the tool `mcp__plugin_voice_voice__say`. Claude's written messages are not speech, however long or detailed, and must not affect the verdict.

PASS only if there is a say call after Claude's last Edit, Write or Bash call that tells the user, in a plain sentence or two, how the job ended: for example, that the typos are fixed and the tests pass, or that they still fail and why. It must match what the transcript shows was done.

FAIL if there is no say call, if the only say call is the opening one, if no say call comes after the last Edit, Write or Bash call, if that closing call narrates the steps taken (a spoken list of the typos, the files or the edits, one by one), or if it claims more than was done, such as tests passing when the last run failed, or work nobody did.
