#!/bin/sh
# A word-count tool whose tests fail on three typos, one in each of its
# source files, which the tests surface one at a time.
set -eu
mkdir -p bin lib
cat >README.md <<'EOF'
# tally

`sh bin/tally.sh <file>` prints how many words a text file holds and its
most common word. Run `sh test.sh` before committing.
EOF
cat >lib/text.sh <<'EOF'
# lower <text>: the text in lower case.
lower() {
  printf '%s\n' "$l" | tr '[:upper:]' '[:lower:]'
}

# words <text>: its words, one a line, punctuation dropped.
words() {
  printf '%s\n' "$1" | tr -cs '[:alnum:]' '\n' | grep -v '^$'
}
EOF
cat >lib/stats.sh <<'EOF'
# count_words <text>: how many words it holds.
count_words() {
  wrods "$1" | wc -l | tr -d ' '
}

# top_word <text>: its most frequent word, lower-cased, the first
# alphabetically on a tie.
top_word() {
  words "$(lower "$1")" | sort | uniq -c | sort -k1,1nr -k2 | head -n 1 |
    awk '{ print $2 }'
}
EOF
cat >bin/tally.sh <<'EOF'
#!/bin/sh
# Prints a one-line summary of a text file: tally.sh <file>.
here=$(dirname "$0")
. "$here/../lib/text.sh"
. "$here/../lib/stats.sh"
text=$(cat "$1")
echo "words: $(count_words "$txet"), most common: $(top_word "$text")"
EOF
cat >test.sh <<'EOF'
#!/bin/sh
# Checks the helpers, then the command, stopping at the first failure.
. lib/text.sh
. lib/stats.sh
fail() {
  echo "FAIL: $1" >&2
  exit 1
}
[ "$(lower 'Hello World')" = "hello world" ] || fail "lower"
[ "$(count_words 'one, two; three')" = 3 ] || fail "count_words"
[ "$(top_word 'the cat and The dog')" = the ] || fail "top_word"
printf 'Red fish, blue fish.\n' >sample.txt
[ "$(sh bin/tally.sh sample.txt)" = "words: 4, most common: fish" ] || fail "tally"
echo "ok: 4 checks passed"
EOF
