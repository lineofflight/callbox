# voice

Talk with your agents.

voice has 2 parts:

- `say` lets coding agents speak: Claude Code, Codex, Grok, Copilot in
  VS Code, Antigravity and Pi. An agent says a sentence or two when it
  starts on something and again when it's done, so you can look away
  while it works.
- `listen` lets you speak to them. Hold or tap a key and talk, and your
  words are typed as you go into whatever has focus, such as an agent's
  prompt. It never presses Enter, so you read it over before you send
  it.

Kokoro speaks and Parakeet hears, both on your own machine, and nothing
said either way leaves it. Each agent and each project can have its own
voice, so you can tell by ear who is talking.

voice runs in the background as one process: `voice start` runs it,
now and at every login, and `voice stop` stops it. say is on whenever
voice runs.

listen is the part you switch: `voice start listen` turns it on, and
`voice stop listen` turns it off. With it on, starting a dictation stops
whatever an agent is saying, so it never talks over you.

voice joins 2 earlier tools: PSST, which gave agents speech, and
dictation, which typed what you said.

## Install

voice needs a Mac with Apple Silicon and macOS 14 (Sonoma) or later.
Intel Macs aren't supported. It builds on Windows 11 and Linux too: see
[Windows](#windows) and [Linux](#linux).

There is no release yet, so you build it. You need Rust 1.92 or later
and Xcode's command line tools. From a clone of the repository,
lineofflight/voice, which is private for now:

    scripts/install.sh

The script builds voice and wraps it in an app signed with your
Developer ID. It installs it as `~/Applications/Voice.app`, links the
`voice` command from `~/.local/bin`, and runs `voice start`.

That registers voice with launchd, so it starts at login, and starts it
now, with say on. If `voice` isn't found afterwards, put `~/.local/bin`
on your `PATH`.

The first start downloads say's model, Kokoro, about 80 MB on a Mac and
330 MB elsewhere, and `voice start` says how far it has got:

    voice is starting: downloading the kokoro model, 30 of 48 MB
    ...
    voice is starting: loading the models
    voice running (pid 4242).

listen stays off until you turn it on:

    voice start listen

The first time, that fetches listen's model, Parakeet, about 1.2 GB.
Then it walks you through what macOS must grant voice for listen: the
Microphone, to hear you, and Accessibility, to see its key and type.

    fetching the speech model first, once: about 1.2 GB on a Mac, 0.7 GB elsewhere
    ...
    listen: waiting for the Microphone and Accessibility
      Microphone     asking macOS: allow it in the dialog
      Microphone     granted
      Accessibility  opening System Settings: switch Voice on
      Accessibility  granted
    listen ready: hold Right Command to dictate

Once you grant Accessibility, voice starts itself again so it can see
the key: say goes quiet for a few seconds, that one time. If you denied
the Microphone before, it opens the Microphone's pane in System Settings
instead of the dialog.

voice never asks macOS for anything on its own: only `voice start
listen` has it ask. Ctrl+C leaves listen on, waiting, and it comes on by
itself once the grants are there. From a script, `voice start listen`
doesn't wait: it says what is missing and exits 1.

Signed with the same Developer ID, the grants survive reinstalls.
Without one in your keychain the script signs ad hoc, and macOS asks
again after every install. To sign with a particular identity, name it
in `VOICE_SIGN_IDENTITY`, in the environment or in a `.env` file at the
repository root.

To update, pull and run the script again: it stops voice, replaces the
app and starts it again, with listen on or off as you left it. With
`--no-start` it installs without starting; run `voice start` when
you're ready. It never touches your agents' configuration, so connect
them next: see [Agent integrations](#agent-integrations).

Once there is a release, a Homebrew cask installs the notarized app
instead, in `/Applications`:

    brew install --cask lineofflight/tap/voice
    voice start

### If the build stalls

The `ort` crate's build script downloads ONNX Runtime from
`cdn.pyke.io` on first build. An outbound firewall such as Little
Snitch must allow that host, or the build stalls with no error. If you
can't allow it, fetch the archive by hand:

1. Find the row for your target and feature set (`coreml` on macOS) in
   `~/.cargo/registry/src/.../ort-sys-<version>/build/download/dist.tsv`.
2. Download it with `curl -4 -sSL -o ort.tar.lzma2 <url>`.
3. Check `shasum -a 256 ort.tar.lzma2` against that row's hash.
4. Create `~/Library/Caches/ort.pyke.io/dfbin/<target>/<hash>/` and
   extract into it with `xz -dc --format=raw --lzma2=dict=64MiB
   ort.tar.lzma2 | tar -x -C <that directory>`.

The archive is a tar stream, so decompressing alone leaves a blob
instead of the files ort-sys expects.

### Windows

voice builds for Windows 11, and its Windows code is type-checked from
a Mac, but voice itself has not yet run there. say built and passed its
tests on Windows 11 for ARM before it joined voice.

You need Rust, Git and Visual Studio Build Tools 2022. Clone the
repository and run the script in an ordinary terminal, not one run as
administrator:

    powershell -ExecutionPolicy Bypass -File scripts\install.ps1

`-ExecutionPolicy Bypass` lets that one script run and changes no
setting. If something is missing, the script names it and prints the
`winget` command that installs it:

    voice cannot be built here yet. Missing:
      Rust. Get it, then open a new terminal:
          winget install Rustlang.Rustup

The script installs `voice.exe`, and the `DirectML.dll` it loads, to
`.local\bin` in your profile, and runs `voice start`, which registers
voice with Task Scheduler, so it starts when you log on, and starts it
now, with no window. It never edits your `PATH`: if that directory isn't
on it, the script prints the line that adds it.

For dictation, `voice start listen` turns listen on, as on a Mac. To
update, pull and run the script again; `--no-start` installs without
starting. `scripts\uninstall.ps1` removes voice and its task, and leaves
your models, history, stats and config.

What differs from the Mac:

- If voice crashes, it starts again within 10 seconds. A second
  `voice.exe` in Task Manager is the one that watches for that.
- Run `voice start`, `voice stop` and the uninstall script from the same
  kind of terminal each time. A task made in one run as administrator
  can only be removed from one.
- An agent you reach over SSH into the PC is refused: it runs outside
  your desktop session. Agents inside WSL have not been tried.
- In `config.toml` a project's path goes in single quotes, or with `/`:
  `[projects.'C:\code\app']`. Save your files as UTF-8; Windows
  PowerShell's `>` writes UTF-16, and voice says so when it meets one.
- The key is watched by a keyboard hook: see
  [The key on Windows](#the-key-on-windows).

### Linux

voice builds on Linux, and `scripts/check-linux.sh` builds and tests it
in an Ubuntu VM. To build it you need Rust and, on Ubuntu:

    sudo apt-get install build-essential cmake pkg-config libclang-dev libasound2-dev libssl-dev libxkbcommon-dev
    cargo build --release

Nothing starts voice at login on Linux, so run it from your
compositor's session, where Wayland's variables are: `exec voice run`
in sway's config (see [The key on Linux](#the-key-on-linux)).

`voice start` and `voice stop` work against that running voice: `voice
stop` stops it, and `voice start listen` turns listen on in it. With
none running, `voice start` says how to start it:

    voice: voice is not running; run `voice run` from your session (`exec voice run` in sway's config)

## Running it

    voice start                 run voice in the background, now and at every login
    voice start listen          turn listen on, now and at every login
    voice stop listen           turn listen off, now and at every login
    voice stop                  stop voice, and no longer start it at login
    voice status [--json]       show voice and each part: say's agents and listen's key
    voice listen                hear you once and print what you said
    voice config                change settings
    voice models [say|listen]   show each part's models; --fetch gets what is missing
    voice devices               list audio devices
    voice run                   run voice in the foreground

`voice start listen` runs voice first if it isn't running. `voice
models` takes `say` or `listen`, and both parts when you name neither.
`voice --help` lists every command, and `voice <command> --help` its
options.

`voice status` shows voice, with say under it, then listen:

    voice: running, v0.1.0, pid 4242
      State: idle
      Not muted
      Agents:
        none connected
      Config: /Users/you/.config/voice/config.toml
    listen: on
      recogniser  Core ML
      key         right-command
      now         idle
      dictations  3

While voice is starting, its line says how far it has got, as in
`voice: starting, pid 4242: loading the models`. listen waiting for a
grant says which, and how to give it:

    listen: on, waiting for Accessibility; `voice start listen` asks for it

With voice stopped, it reads:

    voice: not running; `voice start` starts it
    listen: off

and names what holds say's port meanwhile, if anything, such as `port
8642 is held by another service; stop it before voice start`. `voice
start` refuses to start voice over another service on that port.

`voice status --json` prints `{"daemon": ..., "say": ...}`: voice's own
status, with each part's state, listen's rows and, on a Mac, the grants;
and say's raw `/health` response. Each is `null` when it doesn't answer,
and say is `null` too when another service holds its port.

`voice stop listen` turns listen off and lets go of its model, the key
and the microphone, while say runs on. voice remembers which, so listen
stays on or off as you left it through a restart or a reboot.

`voice stop` stops voice and takes it out of launchd, or Task
Scheduler, and keeps the app and every file: `voice start` brings it
back. say has no switch of its own: `voice mute` silences it (see
[Commands](#commands)).

`voice run` runs voice in the foreground, logging to the terminal, with
say on and listen if you turned it on: it is what launchd runs. `voice
run say` and `voice run listen` run one part alone, for development,
and leave listen's saved choice as it was.

`voice run listen` takes `--input <WAV>`, to hear a file from its start
at each dictation instead of the microphone, `--output <FILE>`, to
append what it would type to a file instead of typing it, and
`--no-keys`, to leave the key alone so only `voice key press` and the
like start a dictation. With all 3 it needs no grant.

`voice models` lists each part's models, present or missing, and
`--fetch` downloads what is missing. Each part also fetches its own the
first time it starts.

### Files

| What | Mac | Linux | Windows |
| --- | --- | --- | --- |
| `config.toml`, `vocabulary.txt` | `~/.config/voice` | `$XDG_CONFIG_HOME/voice` | `.config\voice` in your profile |
| say's stats, `voice.db`; listen's `history.txt`; `parts.toml`, whether listen is on | `~/.local/share/voice` | `$XDG_DATA_HOME/voice` | `.local\share\voice` in your profile |
| Models, `agents.json` | `~/Library/Caches/voice` | `$XDG_CACHE_HOME/voice` | `%LOCALAPPDATA%\voice\cache` |
| Logs | `~/Library/Logs/voice` | `$XDG_CACHE_HOME/voice/logs` | `%LOCALAPPDATA%\voice\logs` |

On Linux the XDG directories fall back to `~/.config`, `~/.local/share`
and `~/.cache`. On a Mac `$XDG_CONFIG_HOME` and `$XDG_DATA_HOME` are
honored too. voice's socket, `voice.sock`, which the commands reach it
through, is in the cache directory, or on Linux at
`$XDG_RUNTIME_DIR/voice.sock`.

voice in the background logs both parts to one daily file,
`voice.log.<date>`, the last 7 days kept. On a Mac, `voice.launchd.log`
beside it only catches a panic or anything printed before logging
starts, so it stays small.

Everything you set is in `config.toml`. voice reads one variable of its
own, `VOICE_PORT`, which moves say off 8642, along with every command
that talks to it: a test or a development build uses it to stay clear of
the say you run.

For a `voice run` in a terminal, `RUST_LOG=debug` logs more of every
part, and `RUST_LOG=say=debug` more of say alone, leaving the rest at
info. `NO_COLOR` keeps the wordmark in `voice --help` and `voice config`
plain and still.

## say

say is an MCP server agents speak through. Kokoro speaks, in one of its
voices, each with its own accent. say asks for no permissions: it plays
audio and answers on a local port, and that is all it does.

On a Mac Kokoro runs through Core ML, its vocoder on the Neural Engine,
for a tenth of the processor time and 3 times the speed of ONNX Runtime,
which runs it on the CPU elsewhere. The 2 differ by a word here and
there in what Whisper hears back (see [Other languages](#other-languages)).

### Agent integrations

say serves one MCP server, named `voice`, at `http://127.0.0.1:8642/mcp`
(streamable HTTP), with one tool, `say`. Register it with your agent
once voice is running.

An agent can connect while say is still starting. What it says while
the models load, a few seconds, plays once they have. During the very
first start, while the models download, the tool answers how far the
download has got, and the agent carries on in writing.

Claude Code, Codex, Grok and Copilot in VS Code read the server's
instructions themselves, so one command is the whole setup:

    claude mcp add -s user --transport http voice http://127.0.0.1:8642/mcp
    codex mcp add voice --url http://127.0.0.1:8642/mcp
    grok mcp add voice http://127.0.0.1:8642/mcp
    code --add-mcp '{"name":"voice","type":"http","url":"http://127.0.0.1:8642/mcp"}'

Say hi in a new session, in Agent mode for Copilot, and the agent
speaks first. If `code` isn't found, run "Shell Command: Install 'code'
command in PATH" from VS Code's command palette.

Codex may ask before each `say`, depending on your approval settings.
To let it speak without asking, add this to `~/.codex/config.toml`:

    [mcp_servers.voice.tools.say]
    approval_mode = "approve"

Antigravity (agy) loads server instructions lazily, so voice ships a
small plugin that registers the server and adds a one-line rule pointing
the model at them (see [integrations/agy](integrations/agy/README.md)).
From your voice checkout:

    agy plugin install ./integrations/agy
    agy plugin enable voice

Pi, 1.0 or later, has MCP built in but shows the model no more than one
line of a server's instructions. say gives Pi the instructions in the
tool's description instead, which the model reads once Pi declares the
tool to it, so one command is the setup there too:

    pi mcp add voice --url http://127.0.0.1:8642/mcp --exposure direct

Without `--exposure direct` the model only sees a line pointing at the
server's `guide` tool, which returns the instructions: the larger models
follow it, the smaller ones mostly don't. Keep the name `voice`: that
line calls the tool by it.

Pi doesn't ask before a tool call. If you installed `pi-mcp-adapter`,
remove it with `pi remove npm:pi-mcp-adapter`: it replaces the built-in
support, and Pi then ignores this entry.

For any other client that drops the instructions, `voice prompt` prints
them.

The instructions ask the agent to speak first in every turn, a sentence
or two, and once more at the end when it began by saying what it would
do. It speaks in your language when say speaks it and in English
otherwise (see [Other languages](#other-languages)), in a persona to
suit the voice's accent: dry British for `bf_emma`, upbeat can-do
American for `af_heart`, faintly unimpressed French for `ff_siwis`, and
so on for each of the 8 accents. Models drift now and then, and nothing
enforces it.

Not yet: Cursor, and the ChatGPT desktop app, which does not speak.

### Agents on other machines

An agent on a machine you SSH into can use say too. Forward say's port
back to your Mac when you connect:

    ssh -R 8642:127.0.0.1:8642 workbox

On that machine, `127.0.0.1:8642` now reaches say, so register it there
exactly as on the Mac, with the same URL. Speech plays through the Mac.
say accepts the connection because it arrives from your own `ssh`.

To make it permanent, put the forward in `~/.ssh/config` under that
host:

    Host workbox
        RemoteForward 8642 127.0.0.1:8642

There are 2 cautions. On a shared machine, anyone who can reach its
`localhost:8642` can use your say while the session is open: make it
speak, mute it or stop voice, and read what `voice status` shows. And
say sees your `ssh` process, not the agent behind it: `voice status`
may list it as `ssh`, and a project's voice follows the directory you
ran `ssh` from.

### Commands

    voice say TEXT...    speak text, to audition a voice
    voice hush           stop what is being said, and drop what is queued
    voice mute [FOR]     silence agents, for 30m, 1h, ... or until unmuted
    voice unmute         let agents speak again

`voice say` takes `--voice ID`, `--speed N` and `--language CODE` over
your settings. `voice hush` is the one to bind to a key: it cuts an
agent off mid-sentence, and the next thing an agent says plays as usual.

### Configuration

`voice config` opens a settings screen. Enter opens a picker for the
setting under the cursor, Enter again saves the choice, and Esc goes
back without saving.

Voices are listed by name under their accents, each with its id beside
it; ←→ move the speed and volume sliders, and `p` plays a preview. Tab
moves between its tabs: Say, Project, Agents, Listen, Status and Stats.

It saves to `~/.config/voice/config.toml` (or under
`$XDG_CONFIG_HOME`), which you can also edit by hand. say's settings sit
at the top of the file:

    voice = "bf_emma"   # a voice id, as voice config lists them
    speed = 1.0         # 0.7 to 1.5
    volume = 0.8        # 0.1 to 1.0, under your computer's volume

Those are the defaults. Every voice speaks English, each with its own
accent: `ff_siwis` sounds French, `jf_alpha` Japanese. Spanish, French,
Italian, Portuguese, Hindi and Japanese are spoken natively too, in
whatever voice you use (see [Other languages](#other-languages)).

say reads the file again when it changes, so a change applies from the
next reply without a restart. A new voice downloads when it first
speaks. The persona is fixed when an agent connects, so restart the
agent after switching to a voice with another accent.

A bad value or an unknown key is logged and ignored, and a number out
of range is moved to the nearest limit. A file that is not valid TOML is
logged and not used: say keeps the settings it had, or the defaults
when it starts.

`voice status` shows the file say watches as `Config`. If
`$XDG_CONFIG_HOME` differs between the shell that started voice and the
one running `voice config`, they read different files; `voice
config` warns when say watches another file than the one on screen.

The Status and Stats tabs are read-only. Status shows voice and its
parts, the connected agents, the config file and the cached models.
Stats shows a heatmap of replies over the last year, and reply,
listening and streak figures, overall and per agent; `r` cycles All
time, Last 7 days and Last 30 days.

### Per project

Agents working in a directory can sound different. Give it an entry in
the same `config.toml`:

    voice = "bf_emma"

    [projects."~/code/website"]
    voice = "am_fenrir"
    speed = 1.1

An entry sets `voice`, `speed`, or both. Volume is user-wide, and an
entry that sets it is warned about and ignored.

The directory starts with `~/` or `/` and covers everything under it,
so subfolders and worktrees inside the repository count; a worktree
elsewhere needs its own entry. When entries nest, the nearest directory
wins.

Each key comes from the entry if it sets it, else the top of the file,
else the default, so an entry that sets only `voice` keeps your `speed`.
Agents in 2 different repositories can speak in different voices,
each with the persona that fits its voice. If an entry's voice fails to
download, the voice say started with speaks instead.

Run `voice config` inside a project and its Project tab edits the
nearest entry, else one for the repository's root. A row the entry
leaves out reads `default (<value>)`; setting one writes the entry, and
⌫ sets a row back to default. `voice status` shows each agent's voice
and project directory (`--json` adds its speed).

### Per agent

An agent can sound the same wherever it works. Give it an entry keyed by
its name, exactly as `voice status` shows it (the MCP client name, else
the command's, else its process name):

    voice = "bf_emma"

    [agents.codex]
    voice = "bm_george"

    [agents.claude]
    voice = "bf_isabella"

An entry sets `voice`, `speed`, or both, by the same rules as a
project's, and is not nested inside one. Precedence, key by key: the
agent's own entry, then its project's, then yours.

The Agents tab in `voice config` lists the agents connected now and any
named in the file, those not connected dim. Enter opens one's Voice and
Speed rows, which work like a project's, and Esc goes back to the list.

### Other languages

Agents speak in the language you write in when say speaks it, and in
English otherwise: the instructions have them pass the language's code
to `say` as `language`, and the written reply stays in the
conversation's language. `voice say --language es` does the same from
the command line.

English is spoken in your voice and its accent. Another language is
phonemized by Charsiu (see [Credits](#credits)) and spoken in that same
voice: `bf_emma` speaks Spanish in Emma's own, English-accented
Spanish, just as `em_alex` speaks it in his. The table shows how much
Whisper mishears when say speaks test sentences in each language, on a
Mac through Core ML and elsewhere through ONNX Runtime:

| Language   | Code | Words misheard, Mac | Elsewhere                  |
|------------|------|---------------------|----------------------------|
| Spanish    | `es` | 1.4%                | 1.4%                       |
| French     | `fr` | 0%                  | 1.3%                       |
| Italian    | `it` | 1.7%                | 0%                         |
| Portuguese | `pt` | 1.5%                | 0%                         |
| Hindi      | `hi` | 10.4%               | 7.9% (espeak's own: 10.4%) |
| Japanese   | `ja` | 2.0% of characters  | 2.0% of characters         |

Portuguese is Brazilian, as Kokoro's `p*` voices speak it. Speed applies
as set, and the persona still follows the agent's voice.

Japanese is read with a dictionary instead, which is too big to embed.
It downloads to the cache (29 MB, 76 MB unpacked) in the background the
first time Japanese is spoken, and `voice models say --fetch` fetches it
too.

No reply waits for the dictionary: until it is there, or if the
download fails, kana are read as written and kanji left out, and say
tries again 10 minutes later. A word in Latin script is spoken in
English, unless the dictionary knows it: GB is read ギガバイト.

### Behavior

- `say` returns at once and the audio plays in the background, a
  sentence at a time, so the first plays while the next is synthesized;
  consecutive calls play in order.
- `voice hush` stops speech in progress and clears the queue. Nothing is
  muted: the next `say` plays.
- `voice mute` silences agents, for when other sound should play
  instead: speech in progress stops, and `say` keeps succeeding but
  plays nothing until `voice unmute` or a restart. `voice mute 1h`
  unmutes by itself after the hour. `voice status` shows a mute, and how
  long is left for a timed one. `voice say` still plays.
- Agents only reconnect on their next request, so say remembers them
  across restarts in `agents.json` in the cache. An agent that exits is
  forgotten within 2 s.
- A word missing from misaki's lexicon, such as Zustand or Ghostty, is
  pronounced as a small model trained on that lexicon guesses it, in
  American or British English to match the voice. One in capitals, such
  as MCP or JSON, is spelled out, and so is its plural, as in APIs.
- Nothing on screen while it speaks. The log is there if you need it.

## listen

listen types what you say into whatever has focus, as you speak.
NVIDIA's Parakeet hears you, on your own machine: on a Mac it runs on
the Neural Engine through Core ML, elsewhere on the CPU through ONNX
Runtime.

It does nothing else. It doesn't rewrite what you said, format it, or
read your screen: an agent reads a misheard word in context, and for the
names it can't know there is a short list (see
[Vocabulary](#vocabulary)).

### The key

The key is Right Command unless you set another.

- Hold it for half a second or more while you speak, and let go to
  stop.
- Tap it and speak. Tap again to stop, or it stops after 15 seconds of
  silence.

Either way the words are typed as you go, half a second or so behind
you.

- Esc cancels: nothing more is typed, and Esc doesn't reach the agent.
- Pressed with another key, as in ⌘C, the key is a shortcut: you hear
  the start sound, as the key goes down, but nothing is typed.

With `fn` as the key, set System Settings > Keyboard > "Press 🌐 key to"
to "Do Nothing", or macOS opens its own picker as well.

If another app comes to the front, or a password field takes the
keyboard, typing stops. A dictation ends with a space, so the next one
follows on.

Starting a dictation stops what an agent is saying, as `voice hush`
does, so say never talks over you.

### Settings

listen's settings are in the same `config.toml`, under `[listen]`, and
on the Listen tab of `voice config`. These are the defaults:

    [listen]
    key = "right-command"   # right-option, right-control, right-shift, fn, f13 to f19
    latency = 640           # or 320: snappier, for 3 times the work
    sounds = true           # macOS's recording sounds as a dictation starts and stops
    volume = 20             # the Mac's volume while you dictate, as a percentage of yours
    history = true          # keep the last 10 dictations
    # on_start = "..."      # a command run as each dictation starts; none by default

As you press the key, the Mac's sound fades down to `volume` percent of
yours, so an agent speaking aloud, or music, neither talks over you nor
reaches the microphone. It fades back up as you stop, before the stop
sound, unless you changed it meanwhile.

A `volume` of 0 mutes it, and 100 leaves it alone. Linux and Windows
leave it alone for now.

`on_start` runs without waiting, as each dictation starts.

A change applies in place: voice reads the file again within 2 seconds
and starts listen again with the new settings, once any dictation in
progress has ended, while say and your agents carry on. `voice config`
restarts nothing. A bad value is logged and its default used.

### History

listen keeps your last 10 dictations, every word heard, even those it
stopped typing because another window came to the front.

    voice history [--clear]   the last 10 dictations, newest first and numbered
    voice copy [N]            copy the last dictation to the clipboard, or the Nth

They are kept in `~/.local/share/voice/history.txt` (or under
`$XDG_DATA_HOME`), readable by you alone, until newer ones push them
out. A dictation canceled with Esc is not kept. `history = false`
keeps none and forgets those kept; `voice history --clear` forgets them
now.

### Hearing you once

    voice listen

has listen hear you once and prints what you said as you say it,
instead of typing it. Enter stops it, as a second tap of the key would,
and so do Ctrl+C and 15 seconds of silence.

Nothing is typed anywhere: the words go only to your terminal, over
voice's socket, and are never logged. Otherwise it is a dictation like
any other: it stops what an agent is saying, plays the sounds, and is
kept in history if history is on.

It needs listen on, and says so when it isn't: `voice start listen`
turns it on. While another dictation runs, it says listen is busy.

### Hearing a file

    voice transcribe WAV [--latency MS] [--chunk-ms MS]

hears a WAV file as listen would and prints the text, then the timings:
how fast it heard, how long the model took to load and warm up, and how
long after the audio ended the last words came. `--latency` is 640 or
320, your setting by default; `--chunk-ms` is how much audio is pushed
at a time, 80 ms as a microphone would deliver it.

### The key on Linux

Wayland lets no app see global keys, so bind one in your compositor to
`voice key`, which reaches voice over its socket:

    voice key press|release|toggle|cancel    press, release, tap or cancel listen's key

`toggle` taps the key, starting a dictation or stopping the one
running, and `cancel` cancels one, as Esc does. Run voice from the
compositor's session, and turn listen on in it once with `voice start
listen`. In sway:

    exec voice run
    bindsym --no-repeat F9 exec voice key press
    bindsym --release F9 exec voice key release

listen types through the compositor's virtual keyboard (sway, Hyprland)
or X11. Wayland doesn't say which app is in front, so typing can't stop
when you switch.

### The key on Windows

listen watches its key with a keyboard hook, so it needs no binding:
Right Command in the config is the right Windows key there, Right
Option is Right Alt, and `fn`, which Windows doesn't see, acts as Right
Control.

## Vocabulary

One file, `~/.config/voice/vocabulary.txt` (or under
`$XDG_CONFIG_HOME`), lists the names and jargon both parts get wrong.
A line holds terms split by commas, or one term, a colon, and the ways
it is said, split by commas:

    Herdr: herder, hurder
    mise: meez
    nginx: /ˌɛnʤɪnˈɛks/
    Ghostty, Kokoro

With several terms before a colon, as in `Ghostty, Herdr: herder`, the
ways after it are the last term's. Lines starting with `#` are comments,
and only the first 200 terms count.

say speaks a term as the first way after its colon. listen types the
term wherever it hears the term itself, or any of its ways, as whole
words, whatever their case. A term with nothing after it changes
nothing for say, and helps listen only by its spelling.

For say, a respelling such as `meez` is ordinary words: the term is
said as say would say them, joined into one word with the stress on the
first, so `Adweek: ad week` gives AD-week. Phonemes go between slashes,
in IPA as you or an agent would write it. The word is then said that way
in any case, in its plural and possessive, and in every language,
whatever say's own dictionary says.

A pronunciation is for a single word in letters. On a term with digits
such as `k8s`, or in phonemes with a sound Kokoro lacks, say ignores it
and logs a warning naming the term, once each time it reads the file
again. On a term of several words it is ignored quietly (logged at
debug): `Claude Code: cloud code` is listen's line, and leaves say as it
was.

For listen, the other ways are what Parakeet mishears the term as. A
real word you also say, like "herder", is replaced too, so list only
names with no English look-alike. Phonemes, and ways with punctuation
in them, are never heard.

The vocabulary is user-wide; a project can't set one. say checks the
file each time it speaks and listen reads it at each dictation, so an
edit needs no restart. `voice status --json` shows how many terms carry
a pronunciation say can use, as `vocabulary_pronunciations`.

## Privacy

Everything runs on your machine. Kokoro speaks and Parakeet hears there,
and nothing said, typed or spoken leaves it or is written to the logs.

The only network traffic is fetching the models, each once: Kokoro from
Hugging Face on the first start and Parakeet on the first `voice start
listen`, a voice from there the first time it speaks, and the Japanese
dictionary from GitHub the first time Japanese is spoken.

On a Mac, voice holds the Microphone and Accessibility for listen
alone, and say uses neither. It checks them without asking, and asks
macOS for them only when `voice start listen` tells it to, never on its
own.

The fact that an agent replied is kept for 7 days and then deleted
outright: when, how long it played, in what voice and language, and how
many characters. An agent's own words are never kept as text at all.

Daily totals, never text, are kept indefinitely, for the Stats tab in
`voice config`. The replies and the totals live in one SQLite database,
`voice.db`, under `$XDG_DATA_HOME/voice` (`~/.local/share/voice` by
default; mode 0600, its directory 0700).

listen keeps your last 10 dictations, unless you turn that off (see
[History](#history)). voice's socket answers only you.

say's local server only answers your own processes. It binds to
127.0.0.1 and checks that the process on the other end of each
connection is yours. It answers a request only when it is addressed
there (or to `localhost` or `[::1]`) by its own port, with no `Origin`,
so a browser page, even one a DNS rebind points at 127.0.0.1, can do
nothing with it: the one request a page can send without an `Origin` is
a plain GET, which changes nothing and whose reply the page cannot
read.

## Uninstall

    voice stop

stops voice and takes it out of launchd, so it no longer starts at
login:

    voice stopped; it no longer starts at login

Running it again just says `voice is not running`. It keeps the app and
your files.

    scripts/uninstall.sh

does the same, then removes `~/Applications/Voice.app` and
`~/.local/bin/voice` and lists what it kept, with sizes: your config,
data, models and logs. Delete those directories to remove them too.

With Homebrew, `brew uninstall --cask voice` takes voice out of launchd
and removes the app, and `brew uninstall --zap --cask voice` removes
those directories as well.

## Credits

The idea of agents speaking comes from [PerIPan](https://github.com/PerIPan)'s
[OpenWhisperer](https://github.com/PerIPan/OpenWhisperer). The
tap-or-hold key follows VoiceInk's hybrid mode.

[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) is hexgrad's,
under Apache-2.0, in the ONNX Community's conversion, and on a Mac in
FluidInference's Core ML conversion,
[kokoro-82m-coreml](https://huggingface.co/FluidInference/kokoro-82m-coreml)
(Apache-2.0), after Lai Yongkang's
[split of the model into 7 stages](https://github.com/laishere/kokoro-coreml)
(MIT), run as FluidAudio's Swift runs it. English is read
by [misaki](https://github.com/hexgrad/misaki) (Apache-2.0), through
Michele Yin's misaki-rs (MIT), in
[lineofflight's fork](https://github.com/lineofflight/misaki-rs), and tagged
by spaCy's small English tagger,
[en_core_web_sm](https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0)
(MIT), run in Rust ([license](crates/say/assets/tagger/LICENSE)).

Unknown words are guessed by Peter Reid's
[graphemes_to_phonemes_en_us](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_us)
and
[graphemes_to_phonemes_en_gb](https://huggingface.co/PeterReid/graphemes_to_phonemes_en_gb),
licensed under Apache-2.0 ([license](crates/say/assets/g2p/LICENSE)).
`scripts/export-g2p.py` converts them to the ONNX files in
`crates/say/assets/g2p/`, which are embedded in the binary.

Words in other languages are phonemized by Charsiu's
[g2p_multilingual_byT5_tiny_12_layers_100](https://huggingface.co/charsiu/g2p_multilingual_byT5_tiny_12_layers_100),
from [CharsiuG2P](https://github.com/lingjzhu/CharsiuG2P), MIT-licensed
(its license ships beside the model); the Hugging Face weights carry no
tag of their own. `scripts/export-charsiu.py` converts it to the int8
ONNX files in `crates/say/assets/charsiu/`, also embedded. Spanish,
French, Italian, Brazilian Portuguese and Hindi each read numbers as
words first and map Charsiu's IPA onto the phonemes their Kokoro voices
were trained on.

Japanese is read by [jpreprocess](https://github.com/jpreprocess/jpreprocess),
OpenJTalk's frontend in Rust, under BSD-3-Clause with OpenJTalk's notice
([license](crates/say/assets/jpreprocess/LICENSE)), with its build of the
naist-jdic dictionary, downloaded on first use under BSD-3-Clause with
the notices of NAIST, UniDic, OpenJTalk and Lindera
([notice](crates/say/assets/jpreprocess/NOTICE-naist-jdic.txt), also
written beside the dictionary). Its kana are mapped onto Kokoro's
phonemes as misaki (Apache-2.0) maps them in its adaptation of
[cutlet](https://github.com/polm/cutlet) (MIT).

Parakeet Unified 0.6B is NVIDIA's (CC-BY-4.0). The Core ML conversion
and the streaming code ported to Rust are
[FluidAudio](https://github.com/FluidInference/FluidAudio)'s
(Apache-2.0); the ONNX export is bobNight's, run through the
[parakeet-rs](https://crates.io/crates/parakeet-rs) crate (MIT). The
tests hear say's speech back with
[Whisper](https://github.com/ggml-org/whisper.cpp) (MIT), which never
ships in voice.

The icon is made from a photo by Holger Ellgaard (CC BY-SA 3.0), and
shared under that license.

Every model's and native library's license is in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), which also says where
none is stated; `scripts/notices.sh` adds every Rust crate's. voice
itself is MIT-licensed ([LICENSE](LICENSE)).

## Development

    cargo test --workspace                                      # no hardware or models needed
    cargo test --release -p say --test spanish -- --ignored     # a language's round trip, with the models
    cargo test --release -p listen --test coreml -- --ignored   # listen's recognizer on the test recordings
    cargo test --release -p voice --test daemon -- --ignored    # voice end to end, with say's models
    cargo test --release -p voice --test listen -- --ignored    # listen end to end, through voice's socket
    cargo run -p say --example kokoro_wav                       # writes kokoro.wav
    cargo run -p say --example agent_hosts -- <pid>...          # the apps hosting those agents
    scripts/make-fixtures.sh                                    # remake listen's test recordings (macOS)
    scripts/check-windows.sh                                    # type-checks the Windows code on a Mac
    scripts/check-linux.sh                                      # builds and tests in a Lima VM

The round trips hear say's speech back with Whisper, which they build
with `cmake` (`brew install cmake`); voice itself has no Whisper in it.
Each language's round trip names where to put Whisper's model if it is
missing.

[AGENTS.md](AGENTS.md) covers how to change voice.
