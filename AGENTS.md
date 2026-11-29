# Working on voice

voice is a Rust workspace, MIT-licensed, macOS first, that builds one
binary, `voice`, with 2 parts: `say`, an MCP server coding agents speak
through, in Kyutai's Pocket TTS, and `listen`, a key that types what you
say into an agent's prompt, heard on a Mac by Parakeet Ultra,
Moondream's post-trained Parakeet TDT v3, in any language, and
elsewhere by NVIDIA's Parakeet Unified in English, the default, or
Parakeet TDT v3 in any language. Every model runs on Core ML on a Mac
and through ONNX Runtime elsewhere. Both
parts run in one daemon, `voice run`, which launchd runs as one job: say
is on whenever it runs, listen turns on and off inside it, and the
commands reach it over its socket or say's port. It merges PSST, which
was say, and dictation, which was listen. Beside the binary, on a Mac, a
small Swift app, Voice Menu Bar, in `macos/menubar/`, runs its commands
from the menu bar. The README describes what it does; this file is how
to change it.

## Before you finish

- Rust 2024. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D
  warnings` and `cargo test --workspace`, all clean.
- Write the failing test first, see it fail, then make it pass.
- A change under `macos/menubar/` also passes `scripts/check-menubar.sh`,
  which builds the app in release and runs the Kit's tests with the
  testing plugins' path given outright: a plain `swift test` under the
  Command Line Tools loses them once another toolchain or a release
  build has used the same `.build`. The app is checked by a run from a
  build directory, never by UI automation.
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
  `cargo test --release -p listen --test ultra -- --ignored` (Ultra,
  on a Mac), `cargo test --release -p listen --test unified -- --ignored`
  (Unified, on either backend, and on a Mac its offline encoder), `cargo
  test --release -p listen --test coreml -- --ignored` (v3 on a Mac),
  `cargo test --release -p voice --test daemon
  -- --ignored` and `cargo test --release -p voice --test listen --
  --ignored`. say also has ignored
  tests in `tests/speech.rs` and in its lib's `tts::pocket` (`cargo test
  --release -p say --lib tts::pocket -- --ignored --test-threads=1`),
  its Core ML backend's on a Mac and its ONNX one's elsewhere; listen's
  `tests/onnx.rs`, v3's, runs off the Mac, in the Linux VM, as does
  `tests/unified.rs` there. listen's lib has one more, in `audio::cue`,
  which hears the stop sound over a dictation's tail through both
  Parakeets (`cargo test --release -p listen --lib audio::cue --
  --ignored`), `tests/tail.rs` hears a word the base tail cuts whole
  in a grown one, through both (`cargo test --release -p listen --test
  tail -- --ignored`), and `tests/pauses.rs` hears the words after
  long pauses, cut short and whole, through both (`cargo test
  --release -p listen --test pauses -- --ignored`), `tests/phantom.rs`
  presses the key through the whole session over the room alone, a
  quiet word, and a sentence, typed within half a second of the key
  (`cargo test --release -p listen --test phantom -- --ignored`), and
  on a Mac
  `tests/joins.rs` hears pairs of recordings as two presses, one
  sentence over both or two, and holds how many are joined, and that
  two sentences never are (`cargo test --release -p listen --test joins
  -- --ignored`). `voice models speech --fetch` gets English's
  pack and the default voice, `voice models dictation --fetch` the Parakeet
  of the language set, and `scripts/fetch-models.sh` every Parakeet,
  which the tests need; another language's pack lands in the cache
  the first time voice speaks it, and the tests fetch nothing. The
  `tts::pocket` checks read the packs in the cache, or the conversion
  tree under `target/pocket-packs` where it exists, and its level check,
  `the_reference_audio_matches_by_level`, also needs the reference clips
  `scripts/pocket-reference.sh` makes in `target/pocket-parakeet/reference/`.
  Among them the encoder's, `the_encoder_matches_kyutai_s_latents`, reads
  Mimi's encoder from the cache, where a `voice clone` puts it, and
  Kyutai's latents in `target/emma-clone/reference/`. `cargo test
  --release -p say --test clone -- --ignored` clones the 10 s prompt
  in `target/emma-clone/` with no token and hears it back beside
  Kyutai's state of it, held to within 2 points of it; it needs the
  encoder and English's projection too, English's pack and Parakeet v3.
  `scripts/make-fixtures.sh` remakes listen's test recordings (macOS
  only), the pairs under `fixtures/joins/` among them. The ignored tests in `audio::playback` (say) and
  `audio::speakers` (listen) play sound or turn the volume down: run
  them only when the user asks.
- Each language's round trip (`crates/say/tests/<language>.rs`) hears
  say's speech back through listen's own Parakeet v3, as say plays it,
  and is held per engine to the error rate it last measured: Core ML's
  on a Mac, ONNX Runtime's in the Linux VM, `f64::NAN` until it is
  measured there. Never loosen one to make it pass. `VOICE=<id>` runs
  one in another voice, whose rates are printed, not held.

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
  `grants::Fake`; nor does a test run `voice start` or `voice dictation
  on`, which register a job with the real launchd and fetch a model.
- Run `ps aux` or `pgrep -fl`: a process listing on this Mac prints a
  live token.
- Run the menu bar from an Applications folder, or install it, unless
  the user asks: from `/Applications` or `~/Applications` it adds itself
  to the login items. A run from a build directory (`scripts/bundle.sh
  <dir>`, then `<dir>/Voice Menu Bar.app/Contents/MacOS/VoiceMenuBar`)
  registers nothing, and its `--settings` opens the window at once, on
  General, and `--agents`, `--you` and `--about` on theirs.
- Run `voice clone` against the real microphone, or print or log the
  user's Hugging Face token. `hub::Token` never shows it and curl reads
  it on stdin; a test gives a clone a WAV file or a fake daemon's
  samples, and no token.
- Add a GPL, LGPL or AGPL dependency, or link one, unless the user
  agrees: voice is MIT, and would only change for a strong software
  reason. Measuring against one locally, as against espeak-ng, is fine.
  Agreed so far: the system's libasound, which the Linux build links.
- Add a dependency without a reason the change can't do without.

## Style

- Match the code around you: short doc comments on public items that
  say why, and terse names.
- Write the name as voice, lower case, in prose and in text users see,
  except in the menu bar app, which writes it Voice, as the apps are
  named; the parts are say and listen in the code, and users see them
  as speech and dictation: commands, settings, status, logs, the README
  and the menu bar name them so. "A dictation" is one spoken stretch.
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

- `lib.rs`: `Os`, say's port: `VOICE_PORT`, else 8642, `Changed`,
  how say and listen tell the daemon that what voice is doing may have
  changed, for `voice now`, and `Feeds`, the level and the words, which
  the daemon hands both parts.
- `level.rs`: how loud what voice hears is now, the microphone's and
  speech's, noted by their audio callbacks in one atomic, only while a
  client of say's `/level` listens, and read there as 0 to 1, in
  decibels from -60 to -15.
- `words.rs`: what a dictation has heard so far, as it would be typed,
  and as it ends, what it came to, noted by listen's session only while
  a client of say's `/words` listens; the last of it alone is held, in
  memory, and let go with the last client.
- `paths.rs`: where every file lives on each system, from `HOME` and the
  XDG variables, and the daemon's socket.
- `ipc.rs`: the socket itself, a Unix socket or on Windows a localhost
  port with a secret, one request line a connection; what is asked is
  the caller's.
- `onnx.rs`, off the Mac: the process's one ONNX Runtime environment,
  which say's Pocket and listen's Parakeet share. A Mac builds no ONNX
  Runtime.
- `vocabulary.rs`: the vocabulary file's format; what a way of saying a
  term means is each part's to decide, but for one marked `~`, a word
  of its own the term is misheard as, which is listen's alone.
- `project.rs`: the directory a `[projects."<dir>"]` entry of the config
  file names, and the entry a directory falls under, its nearest; what
  an entry holds is each part's to read.
- `resample.rs`: resampling, for say's speaker and listen's microphone.
- `verify.rs`: a download checked against its pinned size and sha256,
  for both parts' models.
- `coreml.rs`, on a Mac: the little of Core ML say's Pocket and listen's
  Parakeet both need: loading a compiled model, multi-arrays in single
  and half precision, a prediction, and a model's compute plan.

### say

PSST's speech, in `crates/say/`.

- `src/part.rs`: say inside the daemon: on, it serves agents at once and
  loads the models behind the server; off, as voice ends, it lets go of
  all of it.
- `src/settings.rs`: every user setting, declared once; parsing, writing
  and `voice config` read it.
- `src/config.rs`: say's settings from `config.toml`'s `[speech]`
  table, past the `[dictation]` table; `src/project.rs`: the file, re-read when it changes,
  and its `[projects."<dir>"]` and `[agents.<name>]` entries. A
  project's entry may hold a `vocabulary`, a list of lines as the
  vocabulary file holds them: its respellings are what an agent working
  there is spoken with, put in before the user's as the reply is queued
  (`Speech::speak_for_with`), and say warns of whatever is wrong with
  the list, as listen reads it too.
- `src/vocabulary.rs`: the pronunciations say takes from the vocabulary:
  a respelling is what it speaks; a phoneme form is listen's, skipped
  with one debug line, and a way marked `~` with none.
- `src/language.rs`: the 7 languages say speaks. `Language::ready()` is
  the one switch that offers a language everywhere.
- `src/voices.rs`: the 21 voices, each one's language, source and
  license; only Kyutai's CC BY and CC0 voices are in it. Beside them the
  user's own, a directory each in the data directory's `voices` folder,
  which `scan` finds from `Config::load`, each reload of the config file
  and, in the daemon, a `find` that misses (`rescan_with`, which tests
  never set).
- `src/tts/pocket/`: Pocket TTS, ported from FluidAudio's
  `PocketTtsSynthesizer`. `mod.rs` runs a chunk frame by frame and
  fetches a pack the first time its language is spoken, and lets go of
  one but English's after 15 minutes unspoken, which `part.rs` asks of
  it once a minute; `text.rs` makes
  the text plain, cuts it into chunks and, in English, gives a
  capitalised word inside a sentence to the tokenizer in lowercase
  where that is fewer pieces; `tokenizer.rs` and
  `safetensors.rs` read a pack's tokenizer and a voice's state;
  `coreml.rs` is the backend on a Mac and `onnx.rs` elsewhere.
  `respellings.rs` holds the words English's pack says wrong, respelled,
  and `SENSES`, the words said two ways it reads in the wrong sense in
  some places, each with the part of speech, or the word before it, that
  means that sense, live as in "go live" among them; the user's
  vocabulary overrides both.
  `packs.rs` is the one table of which pack each language speaks from;
  `lineofflight_files.rs` and `onnx_files.rs` pin their files, made by
  `scripts/pin-models.py`.
- `src/tts/pocket/mimi/`: Mimi's encoder, ported from Kyutai's
  `MimiModel.encode_to_latent` to run once a clone, in f32 on the CPU.
  Beside it, `prompt.rs` makes a recording a prompt (mono, 24 kHz, 5 to
  20 s, ending on a pause); `hub.rs` fetches the encoder by range from
  Kyutai's gated repository with the user's token, and each pack's
  projection from the open one; `clone_files.rs` pins those tensors,
  made by `scripts/pin-tensors.py`; and `state.rs` is a voice of the
  user's own as files, its latents and a state a pack.
- `src/clone.rs`: `voice clone`'s steps: the prompt heard as latents,
  kept in the voice's folder, and a state made for each pack in the
  cache. Another pack's is made the first time the voice speaks its
  language, in `tts/pocket/mod.rs`.
- `src/tts/tagger.rs`: spaCy's small English part-of-speech tagger,
  ported from its thinc network and embedded from `assets/tagger/`,
  which `SENSES` tells a word's sense by. Only text with one of its
  words in it is tagged.
- `src/tts/numbers/`: digits read as words, a reader a language, for the
  languages whose packs read digits astray: all but English.
- `src/tts/sentences.rs`: where an utterance breaks into the pieces
  synthesized one at a time.
- `src/mcp.rs`: the `say` tool, its instructions, which Pi reads in
  `say`'s description or from the `guide` tool, and the HTTP endpoints,
  `/level` among them, a WebSocket that sends the level about 20 times a
  second while something is heard and nothing while nothing is, and
  `/words`, one that sends a dictation's words each time they change and
  as it ends, to a client on this machine alone: `here` refuses one whose
  process carries another machine's connections, `ssh`'s, or can't be
  named.
  `track_agents` reads an agent's `X-Voice-Agent` header, its label, on
  every request, the protocol without sessions included.
  The instructions carry `PERSONA`, or the user's `character` in its
  place, read as each session starts.
- `src/mute.rs`: the user's mute, for a span, until a time of day or
  until unmuted, kept in `mute.json` beside `parts.toml` so it outlasts
  voice restarting; quiet hours, the `quiet_hours` setting, a window of
  every day read off the local clock, which `part.rs` hands it once a
  second, and an unmute in them, kept there too until they end; a
  hold, as for a recording, in memory alone; and
  the last 5 timed mutes asked for, in `mutes.json`, which `voice
  status --json` lists for the menu bar.
- `src/speech.rs`: the queue an utterance waits in, synthesized and
  played a sentence at a time, what interrupts it, and the gate it
  waits at while a dictation lasts; who is heard, by the name, project
  and label `/health` gives, told as the line or the gate changes.
- `src/store.rs`: what is recorded of each reply, never its text, for
  the Stats tab. `src/db.rs` keeps the schema a PSST that dictated
  shared the file with.
- `src/agents/`: the agents connected and the apps hosting them. A
  process is one agent, but one that labels itself is one of its own,
  named by its MCP client: every agent on another machine comes through
  the one `ssh`, and one labelled there has no project and is listed
  only while a request carried its label in the last 10 minutes.
  `carrier` says whether a process only carries other machines'
  connections, as `ssh` and `sshd` do.
- `src/models.rs`: what `voice models` lists, and the download that
  fetches a pack or a voice into the cache, resumed when cut off and
  verified against its pin. `prune`, as the daemon starts, removes from
  the cache what an older voice fetched that nothing fetches or reads
  now, `RETIRED` and the Kokoro voices' paths, never through a link.
- Windows' answers, each beside what it stands in for:
  `src/agents/os/win.rs` (processes, and whose a connection is) and
  `src/windows.rs` (the system directory, where every program say runs
  there is named by its full path).

### listen

dictation's key, in `crates/listen/`.

- `src/part.rs`: listen inside the daemon, turned on and off: the
  recogniser, the key and the microphone, and a dictation for a client.
- `src/grants.rs`: what macOS grants listen, Accessibility and the
  Microphone, checked without prompting; `Granter` asks only when told
  to, and `Fake` stands in for it in tests. macOS answers a process's
  Accessibility as it was when the process started, so a grant given
  since is checked in a fresh one, the hidden `voice trusted`, once a
  second while listen waits for it.
- `src/session.rs`: a dictation from key to typed text: when it records,
  holds say as the key goes down and hushes it once the press is a
  dictation, which waits until it ends, stops, recording a tail past
  the key so the last word is heard whole, and types, once, as that
  ends: on a Mac as Parakeet Ultra hears it again whole, elsewhere as
  it streamed, where it began, or once the key is up where a held
  modifier would reach the keys; its join to the last one, whose words it keeps
  10 s for that, and what it keeps in history; or, for a client, its
  words sent back as they come, instead of typed. While a client of
  say's `/words` listens, it notes its words as they come, with what the
  filter holds, and as it ends.
- `src/fix.rs`: that fix: a dictation heard again whole as it ends,
  through the same text filter, and typed as heard so where the
  recogniser's second hearing replaces the stream
  (`Recognizer::replaces`), as Ultra's does; for one like Unified's
  offline encoder, from the first word whose letters differ to the
  last, the second hearing's words in place of the stream's before it
  is typed, the stream's punctuation and capitals kept elsewhere. And
  the join: a dictation that starts within 10 s of the
  last, in the same window with no key or click since that was typed,
  is heard after it as one stretch before it is typed, and where the
  sentence runs on, the first's full stop is taken back, at the cursor,
  and the second typed without its capital, a name's kept. Never once
  the Mac's key tap has counted another key or a click, in another
  window, or for a client. `offered` is the one place that says which
  systems hear a dictation again: a Mac alone.
- `src/tail.rs`: that tail, 0.3 s, and while speech runs into its end,
  on until 160 ms without speech, up to 0.8 s; speech by level, and
  never the stop sound, told by its pitch.
- `src/pauses.rs`: long pauses cut to their first 2.5 s and last 0.3 s
  before the recogniser hears them, the session's and `voice
  transcribe`'s: past about 5 s of the room, Unified drops the first
  word after one, and v3 now and then past 14.
- `src/trigger.rs`: the key's tap-or-hold state machine.
- `src/engine/`: the recognisers, which `load` and `model` choose
  between: on a Mac Ultra for every `language`, elsewhere one for each.
  `ultra.rs`: Parakeet Ultra on Core ML, v3's export and so v3's
  backend, `coreml.rs`, streamed through `tdt.rs` only to show the words
  as they come; as a dictation ends it is heard whole in one pass of
  the 15 s encoder, decoded with each token's step kept for `bias.rs`,
  and that hearing is `reread`'s at once and replaces the stream; over
  15 s, heard in pieces cut at the quietest 400 ms from 8 to 14.9 s
  into each (`split`); and after the one before it (`rejoin`), kept
  until the session lets it go. Parakeet TDT v3, for any language,
  streamed: `tdt.rs` decodes each window afresh and types a word once it
  is whole, after FluidAudio's `TdtDecoderV3` and `AsrManager`;
  `window.rs` says which audio each step hears (`CHUNK` and `HOLDBACK`
  in `mod.rs`, 12 frames each, picked by `examples/sweep.rs`);
  `coreml.rs` is the backend on a Mac and `onnx.rs` elsewhere; on a Mac
  v3 itself now only hears say's round trips back (`v3`).
  `unified/`: Parakeet Unified, for English, trained to stream, at one
  window, `LAYOUT` (70/7/7 frames, 1.12 s); `unified/coreml/` is the
  backend on a Mac, ported from FluidAudio's `StreamingUnifiedAsrManager`
  with its mel front end and RNN-T decoder, and beside it, with `fix`,
  the offline encoder that hears a dictation again (`reread`), and
  after the one before it (`rejoin`), kept until the session lets it
  go, kept on a Mac beside Ultra and unused there; and
  `unified/onnx.rs` elsewhere, through parakeet-rs. `bias.rs`: the vocabulary's terms
  heard, after Hex's rescoring: a span that looks or sounds like a term
  is scored again as the term on its own frames, and a word that may
  begin one waits until that is settled; only Ultra and Unified on Core
  ML feed it, from their joints' top 64 logits, Ultra as it hears a
  dictation again. Letters are compared with their accents folded
  away, the term kept as written; a way marked `~` is a span it always
  scores and the text filter never replaces; and the 64 terms it takes
  are the first listed, a project's before the user's.
- `src/text.rs` and `src/vocabulary.rs`: fillers dropped, words held
  until whole or, for a client, until the recogniser pauses, and shown
  meanwhile as a pause would type them, the user's names put right. A
  way marked `~` is a sound, kept apart from the replacements, and a
  project's lines go before the user's (`Vocabulary::over`).
- `src/project.rs`: the `vocabulary` of the project a folder is under,
  from the config file, read as each dictation starts.
  `src/focus.rs`: which folder that is, the one the app in front works
  in: the document its window names, or in Herdr the focused terminal's
  directory, asked of `herdr-app status` and `ls` and of `hc get`, never
  `hc ls`, which asks every machine; all of it within 150 ms, or the
  dictation goes on with the user's vocabulary alone. What voice runs
  has its grants, so each of Herdr's commands is run only where its
  signature is Herdr's developer's (`focus::signed`), checked once a
  build: run no other program there without such a check. It reaches the
  session as `Output::folder`, which a test's output fakes; only the
  Mac's keyboard answers it, through Accessibility.
  `examples/folder_probe.rs` prints it and how long it took.
- `src/keys/` and `src/output/`: watching the key and typing, per
  system; on a Mac the tap also counts the keys and clicks that could
  move the cursor, and the keyboard deletes, for a join.
  `src/history.rs`: the last 10 dictations.
- `src/audio/`: the microphone, on Linux through PulseAudio where its
  server runs, PipeWire's too, since ALSA's 43 ms drops audio that comes
  in bursts, while say plays through ALSA; in `speakers.rs` the Mac's volume,
  turned down while you dictate; in `cue.rs` the start and stop
  sounds, made of plain tones, written into the cache and played by
  each system's own player; and in `speech.rs` speech told from quiet
  by level, against the dictation's own noise floor, and a note told
  from speech by its pitch.
- `src/config.rs`: the `[dictation]` table, `language` and `fix` among
  it, and `[dictation.background]`, the Mac's other sound while you
  dictate. `src/models.rs`: each language's Parakeet, fetched with
  `curl` and pinned file by file, only the one the language set needs:
  on a Mac Ultra, whatever it is.
- `src/tui/`: listen's tab in `voice config`, You.

### voice

The one binary, in `crates/voice/`.

- `src/main.rs`: the command line.
- `src/part.rs`: say and listen as `voice models` and `voice run` name
  them, speech and dictation.
- `src/daemon/`: `voice run`, the one daemon (`mod.rs`): it serves the
  socket, runs say for as long as it runs, turns listen on and off,
  holds listen back until its grants are there, starts itself again
  once for Accessibility, starts listen again when its settings
  change, records a client for `voice clone` with its own
  Microphone grant, and answers `voice now`: at once, or for a client
  waiting on a change once one comes, which say and listen tell it of,
  or after 5 minutes, and a client gone meanwhile is let go at once.
  `parts.rs` is `parts.toml`, whether listen is on; `protocol.rs` what
  is asked and answered over the socket.
- `src/service/`: `voice start`, `voice stop` and `voice dictation`,
  clients of the daemon: `macos.rs` registers its one launchd job,
  `windows.rs` its one Task Scheduler task and the supervisor that
  starts a crashed daemon again, as launchd does, and `mod.rs` holds
  what they share, and Linux, where nothing registers it.
- `src/checklist.rs`: `voice dictation on` in a terminal, walking you
  through the grants; a pure state machine `service` drives.
- `src/hear.rs`: `voice transcribe` without a file, a dictation whose
  words come back over the socket.
- `src/clone.rs`: `voice clone`, a voice made of a WAV file, or of you
  reading a passage, recorded by the daemon and sent back over the
  socket.
- `src/logging.rs`: the daemon's one daily `voice.log`, and what
  `RUST_LOG` lets through.
- `src/status.rs`: what `voice status` says.
- `src/tui/`: `voice config`, a pure state machine (`app.rs`) drawn by
  `view.rs` and driven by `mod.rs`.
- `src/settings.rs`: `voice config get` and `set`, say's three user-wide
  settings and the character agents speak in, as `speech.<key>`, and
  listen's six, as `dictation.<key>` (five where dictations are not
  heard again), without the screen, and the JSON the menu bar app reads.
- `tests/config_tui.rs` drives `voice config` in a real pseudo-terminal;
  `tests/daemon.rs` runs the daemon end to end, and `tests/listen.rs`
  listen; `tests/cli.rs` the commands.

### Elsewhere

- `macos/`: the app bundle's Info.plist, entitlements and icon
  (`icon.png` is the source of `AppIcon.icns`; it is CC BY-SA 3.0, see
  THIRD_PARTY_NOTICES.md).
- `macos/menubar/`: Voice Menu Bar, a Swift package with no dependency,
  wrapped by `scripts/bundle.sh` in its own bundle beside Voice.app, so
  nothing the grants hang on changes. It runs `voice` and reads only its
  JSON: `status --json`, `history --json`, `config get --json`, `now
  --json`; and, for the window shown while you dictate, `/level` and
  `/words` on speech's port.
  `Sources/VoiceMenuBarKit/` has no AppKit in it and is what `swift
  test` checks: `Locate.swift`, where `voice` is, and whether the app
  registers itself to start at login; `Status.swift`,
  `History.swift` and `Settings.swift`, what its JSON says, and the
  history line ported from OpenWhisperer; `Menu.swift`, what the
  dropdown shows, and the You tab's Dictation switch; `Client.swift`,
  the commands it runs; `About.swift`, what the About tab says and
  links to; `SettingsTab.swift`, the
  window's tabs, General, Agents, You and About, and the flags that
  open them; `Hud.swift`, the window shown while you dictate: `now`,
  the level and words messages, its size, the words on one line and
  where they start, and its setting, which the menu bar keeps in its
  own defaults;
  `Screen.swift`, where windows go.
  `Sources/VoiceMenuBar/` is the app: `AppDelegate.swift`, the item, the
  dropdown rebuilt as it opens, its actions and the login item;
  `SettingsView.swift` and `SettingsModel.swift`, the window, whose
  state lives in the model: under this SDK `@State` and `@FocusState`
  expand through a macro plugin the Command Line Tools lack (`plugin
  for module 'SwiftUIMacros' not found`); `Icon.swift`, the template
  image, the app icon's microphone, which `VoiceMenuBar --icon out.png`
  renders at 4x on a light menu bar and a dark one for a look;
  `Hud.swift`, what shows the window while you dictate, on a thread of
  its own and two WebSockets, and `HudPanel.swift`, the window, which
  `VoiceMenuBar --hud-preview "some words"` shows until it is quit.
- `scripts/bundle.sh`, `install.sh`, `uninstall.sh`, `release.sh`: the
  signed app bundle, installed to `~/Applications`, or notarized for a
  release; `packaging/homebrew/voice.rb` is the cask.
- `scripts/install.ps1` and `scripts/uninstall.ps1`: what
  `scripts/install.sh` and `scripts/uninstall.sh` are on the Mac, for
  Windows. On Windows on ARM the install script asks for Visual Studio's
  Clang and puts it on the `PATH`, as ring and aws-lc compile their C
  with it there.
- `scripts/fetch-models.sh`: all of listen's models, for the tests and
  the Linux VM.
- `scripts/pocket-reference.sh`: Pocket through Kyutai's own PyTorch,
  the reference say's port is checked against by level.
- `scripts/pin-models.py`: a model repository's files pinned as a Rust
  table of `(path, sha256, size)`, the tables `tts/pocket/` reads.
- `scripts/pin-tensors.py`: tensors of Kyutai's safetensors files pinned
  by their place in the file, `tts/pocket/clone_files.rs`, which
  `voice clone` fetches by range.
- `scripts/notices.sh`, `about.toml` and `about.hbs`: the release's
  THIRD_PARTY_NOTICES.md.
- `integrations/agy/`: the Antigravity plugin, the one agent that needs
  files; every other agent's setup is a few lines in the README.
- `integrations/herdr/voice-speaking/`: a Herdr mod, a kept window,
  empty and 0 by 0, that waits on `voice now --json --after <n>`, matches
  its `speaker` to Herdr's agents by its label, a terminal's address or
  the end of one, else by process id, and while one speaks, not while
  you dictate, opens a card like Herdr's own "finished" toast in the
  bottom right corner of Herdr's window, where its notifications show:
  another copy of the mod, which reads who speaks from the window that
  opened it; `herdr-app check` on the folder checks it.
- `evals/cases/`: the eval of how well an agent follows the speak
  instructions, the persona included.

## Evals

`scripts/eval.sh` runs `evals/cases/` through `claude plugin eval`:
fresh Claude Code sessions with only a throwaway plugin named voice,
talking to `voice run speech --serve-only --speak-log` on a free port, so
nothing is heard and neither 7778 nor 8642 is touched. There is one
case, a failing command to run and explain; each grader is one rule of
the instructions, the default persona one of them: the empty home sets
no `character`. The tool is
`mcp__plugin_voice_voice__say`.

- Run it after changing the instructions in `crates/say/src/mcp.rs`
  (`BEFORE_PERSONA`, `PERSONA`, `AFTER_PERSONA`, `rule()`) or `say`'s
  description, and before a release; compare with the last run. Only
  when the user asks: runs are real Claude Code sessions.
- 3 runs on sonnet, with the plugin only; `--runs` and `--model` pass
  through. `VOICE_EVAL_OUT` sets the results directory.
- Reading it: `target/evals/<timestamp>/report.html`, each grader's
  verdict per run; `speak.jsonl` beside it holds every `say` the daemon
  saw.
- A failing grader is a finding about the prompt. Fix the prompt, never
  the grader, unless the grader is wrong.
- Not covered: speech failing, since the silent daemon always answers
  `Queued.`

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

On Linux and Windows the `ort` crate's build script downloads ONNX
Runtime from `cdn.pyke.io` on first build, and stalls with no error
when that is blocked. The README's "If the build stalls" fetches it by
hand with `curl` into ort's cache, on Linux
`~/.cache/ort.pyke.io/dfbin/<target>/<hash>/`. A Mac builds no ONNX
Runtime, so it never fetches it.
