#!/bin/sh
# On a Mac: make listen's test recordings in crates/listen/tests/fixtures
# with macOS's `say`: 16 kHz mono WAVs of prompts one might dictate to an
# agent, each beside its text. `[[slnc N]]` is N ms of silence, to check a
# sentence survives a pause. Under `joins/`, pairs said one after the other
# as two presses of the key are: one sentence over both, or two sentences.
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
# A name with an accent, in a sentence and ending one, beside the word a
# Turkish callbox's saying of it is heard as, said for real.
make gulsu "Samantha (English (US))" "I told the girls that Gülsu is coming."
make gulsu-last "Samantha (English (US))" "Send it to Gülsu."
make girls "Reed (English (US))" "Both girls passed the exam last week."
make yes "Samantha (English (US))" "Yes."
make no "Daniel (English (UK))" "No."
make okay "Karen" "Okay."
mkdir -p joins
pair() { # name voice first second
	say -v "$2" -o "joins/$1-1.wav" --data-format=LEI16@16000 "$3"
	say -v "$2" -o "joins/$1-2.wav" --data-format=LEI16@16000 "$4"
}
# One sentence over two presses.
pair installment "Samantha (English (US))" "I was going to pay the installment" "but actually it can wait until next week."
pair daemon "Daniel (English (UK))" "Can you check whether the daemon" "still crashes when the socket is closed?"
pair folder "Karen" "Let's move the config file" "into the same folder as the tests."
pair token "Moira" "When the token has expired" "the server should return an error."
pair commits "Reed (English (US))" "Please review the last three commits" "and tell me if anything looks risky."
pair parser "Flo (English (UK))" "I think we should rewrite the parser" "before we cut the release."
# One sentence, the second press starting on a name.
pair monday "Samantha (English (US))" "Let's ship the release on" "Monday if the tests pass."
pair linux "Daniel (English (UK))" "After that we should try it on" "Linux as well."
# Two sentences.
pair tests "Karen" "Run the tests again." "Then tell me what failed."
pair build "Moira" "The build is broken." "Can you look at it first?"
pair server "Reed (English (US))" "Why does the server return an error?" "I thought we fixed that yesterday."
pair right "Flo (English (UK))" "That looks right." "Monday works for me."
ls -1 . joins
