#!/bin/sh
# On a Mac: make listen's test recordings in crates/listen/tests/fixtures
# with macOS's `say`: 16 kHz mono WAVs of prompts one might dictate to an
# agent, each beside its text. `[[slnc N]]` is N ms of silence, to check a
# sentence survives a pause.
set -eu
cd "$(dirname "$0")/../crates/listen/tests/fixtures"
make() { # name voice text
	printf '%s\n' "$3" | sed 's/\[\[slnc [0-9]*\]\] *//g' >"$1.txt"
	say -v "$2" -o "$1.wav" --data-format=LEI16@16000 "$3"
}
make refactor "Samantha (English (US))" "Can you refactor the parser so that it handles empty input, and add a test for it?"
make pause "Daniel (English (UK))" "Let's look at the failing build first, [[slnc 900]] then we can update the readme."
make review "Karen" "Please review the last three commits and tell me if anything looks risky before we merge."
make question "Moira" "Why does the server return a four hundred error when the token has expired?"
make long "Reed (English (US))" "I want to split the project into two halves. One half speaks for the agents, and the other half listens to me. Keep it simple, test it on the Mac first, and then make sure it builds on Linux as well."
make short "Flo (English (UK))" "Run the tests again."
make yes "Samantha (English (US))" "Yes."
make no "Daniel (English (UK))" "No."
make okay "Karen" "Okay."
ls -1
