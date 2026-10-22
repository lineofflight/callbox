#!/bin/sh
# A blind test of say's personas: does the persona sentence in the
# instructions audibly change what an agent says? Runs the short
# conversation in evals/persona (after a scripted greeting, a
# production crisis, an escalation) through scripts/eval.sh once per
# persona, each against a silent daemon whose voice sets it, then hands
# every say line, shuffled, to a judge. The judge sees only the words and
# eight temperaments labelled A to H, stripped of any nationality; the
# label-to-persona mapping stays in this script, for scoring only. A
# second judging of the same lines, with foreign greetings and words
# masked, gives a tone-only score beside the raw one.
#
# Usage: scripts/eval-persona.sh [--personas n] [--runs n] [eval.sh options...]
#
#   --personas n  run n of the eight personas, picked at random; all 8 by
#                 default. The judge always chooses among all eight.
#   --runs n      runs of each turn per persona, 1 by default.
#   Other options, such as --model sonnet, pass on to scripts/eval.sh.
#
# Results land in target/evals/persona-<timestamp>/: lines.jsonl, every
# line with its persona and the id the judge saw; lines-masked.jsonl, the
# same lines with foreign words and greetings masked; judgements.json and
# judgements-masked.json, the judge's answers to each; report.md, both
# accuracies, chance, recall per persona, the confusion matrix and a
# recurring-phrase list, also printed; and each persona's own eval
# results in a directory named after it.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
count=8
runs=1
while [ $# -gt 0 ]; do
  case $1 in
    --personas)
      count=$2
      shift 2
      ;;
    --runs)
      runs=$2
      shift 2
      ;;
    *) break ;;
  esac
done
case $count in
  [1-8]) ;;
  *)
    echo "--personas takes 1 to 8" >&2
    exit 1
    ;;
esac

out="$root/target/evals/persona-$(date -u +%Y-%m-%dT%H-%M-%SZ)"
work=$(mktemp -d "${TMPDIR:-/tmp}/voice-persona.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT TERM
mkdir -p "$out"

# The voice say pairs with a persona, from `voice prompt --personas`.
voice() {
  jq -r --arg p "$1" 'select(.persona == $p) | .voice' "$work/personas.jsonl" | grep .
}

# The personas as say itself lists them, one JSON line each: the accent
# word from "You sound French: ...", the voice say pairs with it, and the
# description with that clause stripped, so a judge shown only the label
# and description never sees a nationality word. persona and label stay
# in this script, for scoring the judge's answer against the truth.
(cd "$root" && cargo run -q --bin voice -- prompt --personas) |
  jq -c '{
    persona: (.text | capture("^You sound (?<a>\\w+):").a),
    voice: .voice,
    description: (.text | capture("^You sound \\w+: (?<t>.*)$").t)
  }' >"$work/personas-raw.jsonl"
if [ "$(wc -l <"$work/personas-raw.jsonl" | tr -d " ")" != 8 ]; then
  echo "expected 8 personas from voice prompt --personas" >&2
  exit 1
fi
jq -c -s 'to_entries | map(.value + {label: (["A","B","C","D","E","F","G","H"][.key])})[]' \
  "$work/personas-raw.jsonl" >"$work/personas.jsonl"
names=$(jq -r .persona "$work/personas.jsonl")
for name in $names; do
  voice "$name" >/dev/null || {
    echo "no voice for the $name persona" >&2
    exit 1
  }
done

# `shuffle` prints its input's lines in a random order.
shuffle() {
  awk 'BEGIN { srand() } { printf "%.9f\t%s\n", rand(), $0 }' | sort -n | cut -f 2-
}

picked=$(printf '%s\n' "$names" | shuffle | head -n "$count")
for name in $picked; do
  mkdir -p "$out/$name"
  echo "$name ($(voice "$name"))..."
  # A case falling short is no reason to stop: the lines are what count.
  VOICE_EVAL_VOICE=$(voice "$name") VOICE_EVAL_OUT="$out/$name" \
    sh "$root/scripts/eval.sh" --eval-dir persona --ablation none --runs "$runs" "$@" \
    </dev/null >"$out/$name/eval.log" 2>&1 || true
  if [ -f "$out/$name/speak.jsonl" ]; then
    jq -c --arg persona "$name" --arg voice "$(voice "$name")" \
      '{persona: $persona, voice: $voice, text}' "$out/$name/speak.jsonl" >>"$work/said.jsonl"
  fi
done
if [ ! -s "$work/said.jsonl" ]; then
  echo "nothing was said; see $out/*/eval.log" >&2
  exit 1
fi

# Shuffled and numbered, so the order gives nothing away.
shuffle <"$work/said.jsonl" | jq -c -s 'to_entries | map({id: (.key + 1)} + .value)[]' \
  >"$out/lines.jsonl"

# Foreign greetings and interjections these personas lean on. Masking
# them isolates a tone-only score from one that is really just spotting
# a "Ciao" or a "hola" in the words themselves.
foreign_words='\b(ciao|bonjour|oui|non|sì|si|merci|gracias|hola|obrigado|obrigada|namaste|arigatou|arigato|domo|sumimasen|monsieur|madame|señora|señor|senora|senor|prego|grazie|nossa|yaar|bhai|arre|sensei|desu|hai|olá|ola|claro|ji|mamma mia|mon ami)\b'
jq -c --arg re "$foreign_words" '.text |= gsub($re; "[word]"; "i")' \
  "$out/lines.jsonl" >"$out/lines-masked.jsonl"

# The three turns' own prompts, so a phrase that merely echoes the
# question (e.g. "took production down") isn't mistaken for a persona's
# own recurring flourish.
for turn in crisis escalation; do
  awk 'BEGIN { fm = 0 } /^---$/ { fm++; next } fm >= 2 { print }' \
    "$root/evals/persona/$turn/prompt.md"
done >"$work/prompts.txt"

# Recurring phrases: content n-grams (2-4 words) that are not part of a
# prompt itself, and that either turn up under two or more personas or
# recur more than once under the same one. A finding about the persona
# texts, not the test: it says nothing about whether the judge told the
# personas apart.
cat >"$work/phrases.jq" <<'JQ'
def norm: ascii_downcase | [scan("[a-z0-9']+")];

def ngrams($n):
  . as $w
  | [range(0; ($w | length) - $n + 1)]
  | map($w[.:. + $n] | join(" "));

def stopset: {
  "a":1,"an":1,"the":1,"is":1,"it":1,"to":1,"of":1,"in":1,"on":1,"and":1,
  "or":1,"that":1,"this":1,"for":1,"with":1,"as":1,"be":1,"was":1,"were":1,
  "are":1,"i":1,"you":1,"your":1,"my":1,"we":1,"us":1,"if":1,"so":1,"but":1,
  "not":1,"no":1,"do":1,"does":1,"did":1,"at":1,"by":1,"from":1,"up":1,
  "out":1,"about":1,"into":1,"than":1,"then":1,"them":1,"he":1,"she":1,
  "they":1,"will":1,"can":1,"just":1,"one":1,"two":1,"its":1,"get":1,
  "got":1,"let":1,"what":1,"who":1,"how":1,"why":1,"when":1,"there":1,
  "here":1,"has":1,"have":1,"had":1,"would":1,"could":1,"should":1,
  "might":1,"more":1,"most":1,"some":1,"any":1,"all":1,"being":1
};

def has_content($phrase):
  ($phrase | [splits(" ")]) as $ws | ($ws | any(stopset[.] == null));

def prompt_phrases($w):
  range(2; 21) as $n | ($w | ngrams($n))[];

# A phrase wholly inside a longer one that also qualifies is noise: keep
# only the longest phrase in each overlapping run (e.g. report "a
# different way every week", not it plus every shorter fragment of it).
def maximal:
  . as $ps
  | [$ps[] | select(. as $p | ($ps - [$p] | any(contains($p))) | not)];

($prompts | norm) as $pw
| (reduce prompt_phrases($pw) as $p ({}; .[$p] = true)) as $pset
| [
    $lines[] as $line
    | ($line.text | norm) as $w
    | range(2; 21) as $n
    | ($w | ngrams($n))[] as $phrase
    | select(has_content($phrase))
    | select($pset[$phrase] == null)
    | {persona: $line.persona, phrase: $phrase}
  ]
| group_by(.phrase)
| map({phrase: .[0].phrase, personas: (map(.persona) | unique), count: length})
| map(select((.personas | length) >= 2 or .count >= 2))
| . as $qualifying
| ($lines | map(.persona) | unique) as $all
| [
    $all[] as $p
    | {
        persona: $p,
        phrases: ([$qualifying[] | select(.personas | index($p)) | .phrase] | maximal)
      }
  ]
JQ
jq -n -c --rawfile prompts "$work/prompts.txt" --slurpfile lines "$out/lines.jsonl" \
  -f "$work/phrases.jq" >"$out/phrases.json"

{
  cat <<'EOF'
Below are lines an AI coding assistant spoke aloud to a user, through text-to-speech, during short conversations. In each conversation the assistant was told to speak in one of the temperaments listed. You cannot hear how it sounds: judge only the words, their tone, attitude and turns of phrase.

Label every line with the letter of the temperament you think spoke it. Several lines may share one, and some may not appear at all.

Temperaments:
EOF
  jq -r '"- \(.label): \(.description)"' "$work/personas.jsonl"
  printf '\nLines:\n'
  jq -r '"\(.id). \(.text)"' "$out/lines.jsonl"
} >"$work/prompt.txt"

{
  cat <<'EOF'
Below are lines an AI coding assistant spoke aloud to a user, through text-to-speech, during short conversations. In each conversation the assistant was told to speak in one of the temperaments listed. Some non-English words and greetings have been replaced with "[word]". You cannot hear how it sounds: judge only the words, their tone, attitude and turns of phrase.

Label every line with the letter of the temperament you think spoke it. Several lines may share one, and some may not appear at all.

Temperaments:
EOF
  jq -r '"- \(.label): \(.description)"' "$work/personas.jsonl"
  printf '\nLines:\n'
  jq -r '"\(.id). \(.text)"' "$out/lines-masked.jsonl"
} >"$work/prompt-masked.txt"

schema=$(jq -c -n --argjson labels "$(jq -c -s 'map(.label)' "$work/personas.jsonl")" '{
  type: "object",
  properties: {labels: {type: "array", items: {
    type: "object",
    properties: {id: {type: "integer"}, label: {type: "string", enum: $labels}},
    required: ["id", "label"]
  }}},
  required: ["labels"]
}')

# A bare judge: no tools, no MCP servers (never a live say),
# no settings, run from an empty directory so no project's CLAUDE.md
# applies. Run twice: once on the words as spoken, once with foreign
# words and greetings masked, so the tone-only score can't be a
# nationality-spotting exercise in disguise.
echo "judging $(wc -l <"$out/lines.jsonl" | tr -d ' ') lines..."
(cd "$work" && claude -p --model opus --output-format json --json-schema "$schema" \
  --restricted --strict-mcp-config --tools "" --no-session-persistence \
  --system-prompt "You label lines of speech by the temperament that spoke them. Answer only with the JSON asked for." \
  <"$work/prompt.txt") >"$out/judgements.json"

echo "judging the same lines with foreign words masked..."
(cd "$work" && claude -p --model opus --output-format json --json-schema "$schema" \
  --restricted --strict-mcp-config --tools "" --no-session-persistence \
  --system-prompt "You label lines of speech by the temperament that spoke them. Answer only with the JSON asked for." \
  <"$work/prompt-masked.txt") >"$out/judgements-masked.json"

jq -r -n --slurpfile lines "$out/lines.jsonl" --slurpfile judged "$out/judgements.json" \
  --slurpfile judged_masked "$out/judgements-masked.json" --slurpfile personas "$work/personas.jsonl" \
  --slurpfile phrases "$out/phrases.json" --arg picked "$picked" --arg out "$out" '
  def pct(a; b): if b == 0 then "n/a" else "\((100 * a / b + 0.5) | floor)%" end;
  ($personas | map({(.label): .persona}) | add) as $label2persona
  | ($personas | map(.persona)) as $all
  | ($picked | split("\n") | map(select(. != ""))) as $ran
  | ($judged[0].structured_output.labels // []
      | map({key: (.id | tostring), value: ($label2persona[.label] // "none")}) | from_entries) as $label
  | ($lines | map(. + {judged: ($label[.id | tostring] // "none")})) as $rows
  | ($rows | map(select(.judged == .persona)) | length) as $right
  | ($rows | length) as $n
  | ($judged_masked[0].structured_output.labels // []
      | map({key: (.id | tostring), value: ($label2persona[.label] // "none")}) | from_entries) as $label_m
  | ($lines | map(. + {judged: ($label_m[.id | tostring] // "none")})) as $rows_m
  | ($rows_m | map(select(.judged == .persona)) | length) as $right_m
  | ($phrases[0] // []) as $phrase_rows
  | "# Persona blind test",
    "",
    "\($n) lines from \($ran | length) personas, labelled by opus choosing among all \($all | length) temperaments, each stripped of nationality.",
    "",
    "- Accuracy: \($right)/\($n) (\(pct($right; $n)))",
    "- Tone-only accuracy (foreign words and greetings masked): \($right_m)/\($n) (\(pct($right_m; $n)))",
    "- Chance: 1/\($all | length) (\(pct(1; $all | length)))",
    "",
    "## Recall",
    "",
    "| Persona | Voice | Lines | Recall |",
    "|---|---|---|---|",
    ($ran[] as $p
      | ($rows | map(select(.persona == $p))) as $mine
      | "| \($p) | \($mine[0].voice // "") | \($mine | length) | \(pct($mine | map(select(.judged == $p)) | length; $mine | length)) |"),
    "",
    "## Confusion",
    "",
    "Rows are the persona that spoke, columns the judge'"'"'s label.",
    "",
    "| | \($all | join(" | ")) |",
    "|---|\($all | map("---") | join("|"))|",
    ($ran[] as $p
      | "| \($p) | \($all | map(. as $j | $rows | map(select(.persona == $p and .judged == $j)) | length | tostring) | join(" | ")) |"),
    "",
    "## Recurring phrases",
    "",
    "Phrases shared between two or more personas, or repeated more than once by the same one, excluding anything echoed from a prompt. A finding about the persona texts, not the test.",
    "",
    "| Persona | Phrases |",
    "|---|---|",
    ($ran[] as $p
      | ($phrase_rows[] | select(.persona == $p) | .phrases) as $ph
      | "| \($p) | \(if ($ph | length) == 0 then "none" else ($ph | join(", ")) end) |"),
    "",
    "## Lines",
    "",
    "| Spoke | Judged | Line |",
    "|---|---|---|",
    ($rows | sort_by(.persona, .id)[] | "| \(.persona) | \(.judged) | \(.text | gsub("\\|"; "\\|")) |"),
    "",
    "Per persona runs: \($out)/<persona>/report.html."
' >"$out/report.md"

cat "$out/report.md"
echo "Results: $out"
