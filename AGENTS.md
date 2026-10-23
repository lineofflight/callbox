# Working on voice

voice is a Rust workspace, MIT-licensed, macOS first, that builds one
binary, `voice`, with 2 parts: `say`, an MCP server coding agents speak
through, and `listen`, a key that types what you say into an agent's
prompt, Parakeet on the Neural Engine on a Mac and through ONNX Runtime
elsewhere. Both run in one daemon, `voice run`, which launchd runs as
one job: say is on whenever it runs, listen turns on and off inside it,
and the commands reach it over its socket or say's port. It merges
PSST, which was say, and dictation, which was listen. The README
describes what it does; this file is how to change it.

## Before you finish

- Rust 2024. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D
  warnings` and `cargo test --workspace`, all clean.
- Write the failing test first, see it fail, then make it pass.
- Code for Windows keeps to one rule, so the Mac tests it: tables and
  decisions compile under `cfg(any(windows, test))`, and only the shell
  that calls Windows is `cfg(windows)`. `scripts/check-windows.sh`
  type-checks that shell on a Mac with mingw, clippy and all, without
  running it.
- Code for Linux is checked in the Lima VM `voice`:
  `scripts/check-linux.sh` builds and tests there, transcribes a
  fixture, and drives a run of listen alone through voice's socket.
- Tests that need the models or hardware are `#[ignore]`d. Run them one
  target at a time, never as a bare `cargo test -- --ignored`: for
  example `cargo test --release -p say --test <language> -- --ignored`,
  `cargo test --release -p listen --test coreml -- --ignored`, `cargo
  test --release -p voice --test daemon -- --ignored` and `cargo test
  --release -p voice --test listen -- --ignored`. say also
  has ignored tests in `tests/mcp.rs`, `speech.rs` and `tagger.rs`, and
  in its lib's `tts::g2p`, `tts::japanese`, `tts::kokoro` and, on a Mac,
  `tts::coreml`. A language's round trip runs on the engine of the
  system, Core ML on a Mac, and is held to that engine's own rates;
  `SAY_ENGINE=onnx` runs it through ONNX Runtime on a Mac too, once the
  ONNX model (its URL is in `crates/say/src/models.rs`) has been put in
  the cache by hand, as `voice models` no longer fetches it there. `voice
  models --fetch` gets the models; `scripts/make-fixtures.sh` remakes
  listen's test recordings (macOS only). The ignored tests in
  `audio::playback` (say) and `audio::speakers` (listen) play sound or
  turn the volume down: run them only when the user asks.
- Each language's Whisper round trip (`crates/say/tests/<language>.rs`)
  is held to the error rate it last measured; never loosen one to make
  it pass. Japanese's hard sentences are held at the 9.76% both engines
  measure, Whisper's spellings rather than a regression, as the comment
  on the constant says. Whisper is the ear
  of those tests alone, a dev-dependency of say only: nothing under
  `src/` may use it, and voice downloads no model for it
  (`crates/say/tests/common/mod.rs` says where its model goes).

## Never

- Contact port 7778 or 8642: 7778 is the user's live PSST, 8642 their
  own say. Tests point `HOME` at a temporary directory, remove the
  `XDG_*` variables, as `crates/voice/tests/cli.rs`'s `XDG` list does,
  and point `VOICE_PORT` at a free port: a server a test starts binds
  port 0, and a `voice` binary a test runs gets `VOICE_PORT` set to a
  port nothing answers on.
- Read or write the user's config, data, cache, models or logs in a
  test. `HOME` at a temporary directory (on Windows also `USERPROFILE`
  and `LOCALAPPDATA`) moves every one of them once the `XDG_*`
  variables are removed: `XDG_CONFIG_HOME` and `XDG_DATA_HOME` win over
  it everywhere, and `XDG_CACHE_HOME` and `XDG_RUNTIME_DIR`, which
  places voice's socket, on Linux. voice reads no variable of its own
  for a path. The ignored model tests alone read the models, and never
  write there.
- Log or print what was said, typed or spoken: log that a dictation
  started or stopped and how long it took, or that an agent spoke,
  never the words.
- Start or stop the user's voice, turn listen on or off in it, load
  anything into launchd, run `scripts/install.sh`, run `voice config`
  interactively, play sound, type into apps, turn the volume down, or
  run the eval scripts, unless the user asks.
- Prompt for a grant. The daemon checks the Microphone and
  Accessibility through `listen::grants::Granter`, so a test gives it
  `grants::Fake`; nor does a test run `voice start` or `voice start
  listen`, which register a job with the real launchd and fetch a model.
- Run `ps aux` or `pgrep -fl`: a process listing on this Mac prints a
  live token.
- Add a GPL, LGPL or AGPL dependency, or link one, unless the user
  agrees: voice is MIT, and would only change for a strong software
  reason. Measuring against one locally, as against espeak-ng, is fine.
  Agreed so far: the system's libasound, which the Linux build links.
- Add a dependency without a reason the change can't do without.

## Style

- Match the code around you: short doc comments on public items that
  say why, and terse names.
- Write the name as voice, lower case, in prose and in text users see;
  the parts are say and listen. "A dictation" is one spoken stretch.
- A commit's subject is a plain sentence saying what the program now
  does, the way the README would: "Starting a dictation stops what an
  agent is saying". No `Co-Authored-By`, `Claude-Session` or other
  attribution lines.
- CHANGELOG.md keeps one entry, "First release.", under Unreleased until
  0.1.0 ships; don't log each change there.
- Public docs, the README and anything a user reads, are casual but
  neutral, in short paragraphs of 1 to 3 sentences, with real commands
  and output, digits for numbers, American or neutral spelling, no em
  dashes and no hype.

## Where things are

### common

What say, listen and voice share, in `crates/common/src/`.

- `lib.rs`: `Os`, and say's port: `VOICE_PORT`, else 8642.
- `paths.rs`: where every file lives on each system, from `HOME` and the
  XDG variables, and the daemon's socket.
- `ipc.rs`: the socket itself, a Unix socket or on Windows a localhost
  port with a secret, one request line a connection; what is asked is
  the caller's.
- `onnx.rs`: the process's one ONNX Runtime environment, which say's
  models and, off the Mac, listen's share.
- `vocabulary.rs`: the vocabulary file's format; what a way of saying a
  term means is each part's to decide.
- `resample.rs`: resampling, for say's speaker and listen's microphone.
- `coreml.rs`, on a Mac: the little of Core ML say's Kokoro and listen's
  Parakeet both need: loading a compiled model, multi-arrays in single
  and half precision, a prediction, and a model's compute plan.

### say

PSST's speech, in `crates/say/`.

- `src/part.rs`: say inside the daemon: on, it serves agents at once and
  loads the models behind the server; off, as voice ends, it lets go of
  all of it.
- `src/settings.rs`: every user setting, declared once; parsing, writing
  and `voice config` read it.
- `src/config.rs`: say's settings from `config.toml`, past the
  `[listen]` table; `src/project.rs`: the file, re-read when it changes,
  and its `[projects."<dir>"]` and `[agents.<name>]` entries.
- `src/vocabulary.rs`: the pronunciations say takes from the vocabulary.
- `src/language.rs`: the languages say speaks. `Language::ready()` is
  the one switch that offers a language everywhere.
- `src/tts/`: Kokoro, misaki for English with a BART fallback for
  unknown words, Charsiu plus a per-language mapping for es, fr, it, pt
  and hi, and jpreprocess for Japanese. `kokoro.rs` turns phonemes into
  token ids and speaks them through one of 2 engines: on a Mac the Core
  ML chain in `coreml.rs`, FluidInference's 7-stage conversion ported
  from FluidAudio as listen's Parakeet was, its vocoder on the Neural
  Engine; elsewhere ONNX Runtime, which the Mac still builds for the
  round trips. English is tagged by spaCy's
  small English tagger, ported to Rust in `src/tts/tagger.rs`. misaki-rs
  comes from lineofflight's fork, pinned in the workspace `Cargo.toml` to
  a commit of it, which adds the hooks and the dictionary say needs until
  they are upstream.
- `src/mcp.rs`: the `say` tool, its instructions, which Pi reads in
  `say`'s description or from the `guide` tool, and the HTTP endpoints.
- `src/speech.rs`: the queue an utterance waits in, synthesized and
  played a sentence at a time, and what interrupts it.
- `src/store.rs`: what is recorded of each reply, never its text, for
  the Stats tab. `src/db.rs` keeps the schema a PSST that dictated
  shared the file with.
- `src/agents/`: the agents connected and the apps hosting them.
- `src/models.rs`: Kokoro, as a Mac has it (the Core ML chain) or the
  others do (the ONNX model), its voices and naist-jdic, downloaded and
  verified, each file pinned to a revision and a hash.
- Windows' answers, each beside what it stands in for:
  `src/agents/os/win.rs` (processes, and whose a connection is) and
  `src/windows.rs` (the system directory, where every program say runs
  there is named by its full path).
- `assets/`: the models embedded in the binary, each with its README and
  license. `scripts/export-*.py`, at the repository's root, regenerate
  them from pinned upstream revisions; Python is only needed for that.

### listen

dictation's key, in `crates/listen/`.

- `src/part.rs`: listen inside the daemon, turned on and off: the
  recogniser, the key and the microphone, and a dictation for a client.
- `src/grants.rs`: what macOS grants listen, Accessibility and the
  Microphone, checked without prompting; `Granter` asks only when told
  to, and `Fake` stands in for it in tests. macOS answers a process's
  Accessibility as it was when the process started, so a grant given
  since is checked in a fresh one, `voice trusted`.
- `src/session.rs`: a dictation from key to typed text: when it records,
  hushes say and runs `on_start`, types (live, or after the release where
  a held modifier would reach the keys), stops, and what it keeps in
  history; or, for a client, its words sent back instead of typed.
- `src/trigger.rs`: the key's tap-or-hold state machine.
- `src/engine/coreml/`: the Mac recognizer, FluidAudio's streaming
  Parakeet Unified ported to Rust; `src/engine/onnx.rs` the one
  elsewhere. The latency names the encoder window: 640 ms by default,
  320 ms the option.
- `src/text.rs` and `src/vocabulary.rs`: fillers dropped, words held
  until whole, the user's names put right.
- `src/keys/` and `src/output/`: watching the key and typing, per
  system. `src/history.rs`: the last 10 dictations.
- `src/audio/`: the microphone, and in `speakers.rs` the Mac's volume,
  turned down while you dictate.
- `src/config.rs`: the `[listen]` table. `src/models.rs`: Parakeet,
  fetched with `curl`.
- `src/tui/`: listen's tab in `voice config`.

### voice

The one binary, in `crates/voice/`.

- `src/main.rs`: the command line.
- `src/part.rs`: say and listen, as commands name them, and `Switch`,
  listen alone, which `voice start` and `voice stop` take.
- `src/daemon/`: `voice run`, the one daemon (`mod.rs`): it serves the
  socket, runs say for as long as it runs, turns listen on and off,
  holds listen back until its grants are there, starts itself again
  once for Accessibility, and starts listen again when its settings
  change. `parts.rs` is `parts.toml`, whether listen is on;
  `protocol.rs` what is asked and answered over the socket.
- `src/service/`: `voice start` and `voice stop`, clients of the daemon:
  `macos.rs` registers its one launchd job, `windows.rs` its one Task
  Scheduler task and the supervisor that starts a crashed daemon again,
  as launchd does, and `mod.rs` holds what they share, and Linux, where
  nothing registers it.
- `src/checklist.rs`: `voice start listen` in a terminal, walking you
  through the grants; a pure state machine `service` drives.
- `src/hear.rs`: `voice listen`, a dictation whose words come back over
  the socket.
- `src/logging.rs`: the daemon's one daily `voice.log`, and what
  `RUST_LOG` lets through.
- `src/status.rs`: what `voice status` says.
- `src/tui/`: `voice config`, a pure state machine (`app.rs`) drawn by
  `view.rs` and driven by `mod.rs`.
- `tests/config_tui.rs` drives `voice config` in a real pseudo-terminal;
  `tests/daemon.rs` runs the daemon end to end, and `tests/listen.rs`
  listen; `tests/cli.rs` the commands.

### Elsewhere

- `macos/`: the app bundle's Info.plist, entitlements and icon
  (`icon.png` is the source of `AppIcon.icns`; it is CC BY-SA 3.0, see
  THIRD_PARTY_NOTICES.md).
- `scripts/bundle.sh`, `install.sh`, `uninstall.sh`, `release.sh`: the
  signed app bundle, installed to `~/Applications`, or notarized for a
  release; `packaging/homebrew/voice.rb` is the cask.
- `scripts/install.ps1` and `scripts/uninstall.ps1`: what
  `scripts/install.sh` and `scripts/uninstall.sh` are on the Mac, for
  Windows. `.cargo/config.toml` names clang-cl for Windows on ARM, where
  whisper.cpp, which the tests build, refuses MSVC; the install script
  and CI add Ninja there.
- `scripts/fetch-models.sh`: listen's model, for the Linux VM.
- `scripts/notices.sh`, `about.toml` and `about.hbs`: the release's
  THIRD_PARTY_NOTICES.md.
- `integrations/agy/`: the Antigravity plugin, the one agent that needs
  files; every other agent's setup is a few lines in the README.
- `evals/`: in `cases/` the suite measuring how well agents follow the
  speak instructions, and in `persona/` the conversation the persona
  test runs.

## Evals

`scripts/eval.sh` runs `evals/cases/` through `claude plugin eval`:
fresh Claude Code sessions with only a throwaway plugin named voice,
talking to `voice run say --serve-only --speak-log` on a free port, so
nothing is heard and neither 7778 nor 8642 is touched. Each case is a
realistic prompt; each grader, one rule of the instructions. The tool is
`mcp__plugin_voice_voice__say`.

- Run it after changing the instructions in `crates/say/src/mcp.rs`
  (`BEFORE_PERSONA`, `persona()`, `rule()`) or `say`'s description, and
  before a release; compare with the last run. Only when the user asks:
  runs are real Claude Code sessions.
- 3 runs a case on sonnet, with and without the plugin; `--runs`,
  `--case`, `--tag`, `--model` and `--ablation none` pass through.
  `VOICE_EVAL_VOICE` sets the voice, and so the persona, `bf_emma`
  unless given; `VOICE_EVAL_OUT` the results directory.
- Reading it: `target/evals/<timestamp>/report.html`. WITH is a case's
  score with the plugin, W/OUT without it, Δ what the tool and its
  instructions add. Graders forbidding something in speech (length,
  code, paths) pass trivially without the plugin, so judge each rule by
  its grader's verdicts in the with-plugin runs. `speak.jsonl` beside
  the report holds every `say` the daemon saw.
- A failing grader is a finding about the prompt. Fix the prompt, never
  the grader, unless the grader is wrong.
- Not covered: speech failing, since the silent daemon always answers
  `Queued.`

`scripts/eval-persona.sh` is a blind test of `persona()`. It runs the
conversation in `evals/persona/` (after a scripted greeting, a
production crisis, an escalation, each turn a case continuing the one
before from its `history.jsonl`) once per persona, against a silent
daemon whose voice sets it, the voices coming from `voice prompt
--personas`. Then opus, shown only the spoken lines, shuffled, and the
8 persona descriptions with the nationality stripped out and
labeled A to H, labels each line; the label-to-persona mapping stays in
the script, for scoring only, so a "French" or "Ciao" never reaches the
judge as a shortcut.

- Run it after changing `persona()` or the tone the instructions ask
  for, or to see how a new model plays the personas. Only when the user
  asks, as above. `--personas n` runs n of the 8 at random, `--runs
  n` repeats each turn, and other options go on to `eval.sh`.
- Reading it: `target/evals/persona-<timestamp>/report.md`, beside
  `lines.jsonl` and `judgements.json`. Accuracy well above chance (1 in
  8: the judge always chooses among all 8) means the persona line
  measurably changes speech; the tone-only accuracy beside it re-judges
  the same lines with foreign words and greetings masked, so a giveaway
  word can't carry the score. Recall per persona shows which ones don't
  come through, the confusion matrix what they pass for, and the
  recurring-phrase list which phrases blur 2 or more personas
  together, a finding about the persona texts rather than the test. At
  1 run a persona has 3 lines, so compare runs of the same size.

## Releasing

`scripts/release.sh <version>` checks the code (fmt, clippy, tests),
builds `Voice.app`, signs it with the Developer ID, has Apple notarize
it, staples the ticket, zips it for a GitHub release and renders the
Homebrew cask for lineofflight/homebrew-tap. It refuses unless it runs
on Apple Silicon macOS, the tree is clean, Cargo.toml and
`macos/Info.plist` are at `<version>`, CHANGELOG.md has a `## <version>`
heading, and `cargo-about` is installed: `scripts/notices.sh` writes the
app's THIRD_PARTY_NOTICES.md, adding every Rust crate's license to the
one in the repo, after its `## Rust crates` heading.

- `--dry-run`: signs with whichever identity `scripts/bundle.sh` finds
  and skips notarizing and stapling. Produces
  `dist/Voice-<version>-macos-arm64.zip`, its `.sha256` and
  `dist/voice.rb` for review; touches nothing outside `dist/` and
  `target/`, and never GitHub.
- No flag: the real build. Needs a Developer ID Application identity in
  Keychain, `VOICE_SIGN_IDENTITY` or the first there is, and a stored
  `notarytool` keychain profile, `VOICE_NOTARY_PROFILE`, `lineofflight`
  unless set (`xcrun notarytool store-credentials lineofflight` once);
  or, for CI or a locked screen, an App Store Connect key in
  `NOTARY_KEY`, `NOTARY_KEY_ID` and `NOTARY_ISSUER`.
- `--no-wait`: submits to Apple and stops there, printing how to finish
  once Apple accepts it.
- `--publish`: also tags, pushes the tag and runs `gh release create`
  (needs `gh auth login`). A human runs this by hand; nothing here runs
  it for you. It prints the steps to copy `dist/voice.rb` into the tap
  afterwards.

## Network

On this Mac, Little Snitch guards the network: a new binary's connection
may hang until the user allows it, while `curl` and `cargo` are allowed.
Fetch with `curl`. If something hangs on the network, stop and say so;
don't work around it.

The `ort` crate's build script downloads ONNX Runtime from `cdn.pyke.io`
on first build, and stalls with no error when that is blocked. The
README's "If the build stalls" fetches it by hand with `curl` into
`~/Library/Caches/ort.pyke.io/dfbin/<target>/<hash>/`.
