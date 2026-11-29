# voice

Voice in, voice out, for your agents. It all runs on your computer.

Your agents tell you out loud what they're doing: a few words when
they start on something, and a sentence or two when they're done, so
you can look away while they work. You hear the gist. The reply itself
stays on screen, in full, and is never read out.

You talk back. Hold a key, or tap it, and speak: when you stop, your
words are typed into whatever has focus, usually the agent's prompt. It
never presses Enter, so you read it over before you send it.

While you talk, your agents fall quiet, and anything they say in the
meantime waits until you're done.

It works with Claude Code, Codex, Grok, Copilot in VS Code, Antigravity
and Pi. Each agent and each project can have its own voice, so you can
tell by ear who is talking.

Kyutai's Pocket TTS speaks and NVIDIA's Parakeet hears, both on your
own machine, so nothing you or your agents say leaves it.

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
`voice` command from `~/.local/bin`, and runs `voice start`. It installs
Voice Menu Bar beside it and opens it too (see [The menu
bar](#the-menu-bar)); with Homebrew, open Voice Menu Bar once from
`/Applications`, and it starts at login from then on.

That registers voice with launchd, so it starts at login, and starts it
now, ready for your agents. If `voice` isn't found afterwards, put
`~/.local/bin` on your `PATH`.

The first start downloads the speech model, Pocket TTS: its English
pack, about 360 MB on a Mac and 170 MB elsewhere, and the voice, about
6 MB. `voice start` says how far it has got, a file at a time:

    voice is starting: downloading Pocket TTS, English (90 of 144 MB)
    ...
    voice is starting: loading the models
    voice running (pid 4242).

Dictation stays off until you turn it on:

    voice dictation on

The first time, that fetches dictation's model: on a Mac Parakeet
Ultra, about 630 MB, and elsewhere Parakeet Unified for English, about
660 MB. Then it walks you through what macOS must grant voice for
dictation: the Microphone, to hear you, and Accessibility, to see its
key and type.

    fetching dictation's model first, once: about 630 MB
    ...
    dictation: waiting for the Microphone and Accessibility
      Microphone     asking macOS: allow it in the dialog
      Microphone     granted
      Accessibility  opening System Settings: switch Voice on
      Accessibility  granted
    dictation ready: hold Right Command to dictate

Once you grant Accessibility, voice sees it within a second and starts
itself again so it can watch the key: your agents go quiet for a few
seconds, that one time. If you denied the Microphone before, it opens
the Microphone's pane in System Settings instead of the dialog.

voice never asks macOS for anything on its own: only `voice dictation
on` has it ask. Ctrl+C leaves dictation on, waiting, and it comes on by
itself once the grants are there. From a script, `voice dictation on`
doesn't wait: it says what is missing and exits 1.

Signed with the same Developer ID, the grants survive reinstalls.
Without one in your keychain the script signs ad hoc, and macOS asks
again after every install. To sign with a particular identity, name it
in `VOICE_SIGN_IDENTITY`, in the environment or in a `.env` file at the
repository root.

To update, pull and run the script again: it stops voice, replaces the
app and starts it again, with dictation on or off as you left it. With
`--no-start` it installs without starting voice or opening the menu
bar; run `voice start` and open Voice Menu Bar when you're ready. It
never touches your agents' configuration, so connect them next: see
[Agent integrations](#agent-integrations).

Once there is a release, a Homebrew cask installs the notarized app
instead, in `/Applications`:

    brew install --cask lineofflight/tap/voice
    voice start

### If the build stalls

On Linux and Windows, the `ort` crate's build script downloads ONNX
Runtime from `cdn.pyke.io` on first build. An outbound firewall must
allow that host, or the build stalls with no error. A Mac builds no ONNX
Runtime, so this never happens there. If you can't allow it, fetch the
archive by hand:

1. Find the row for your target and feature set in
   `~/.cargo/registry/src/.../ort-sys-<version>/build/download/dist.tsv`.
2. Download it with `curl -4 -sSL -o ort.tar.lzma2 <url>`.
3. Check `sha256sum ort.tar.lzma2` against that row's hash.
4. Create `dfbin/<target>/<hash>/` in ort's cache,
   `~/.cache/ort.pyke.io` on Linux or `%LOCALAPPDATA%\ort.pyke.io` on
   Windows, and extract into it with `xz -dc --format=raw
   --lzma2=dict=64MiB ort.tar.lzma2 | tar -x -C <that directory>`.

The archive is a tar stream, so decompressing alone leaves a blob
instead of the files ort-sys expects.

### Windows

voice builds for Windows 11, and its Windows code is type-checked from
a Mac, but voice itself has not yet run there. Its speech, as PSST,
built and passed its tests on Windows 11 for ARM before it joined voice.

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

For dictation, `voice dictation on` turns it on, as on a Mac. To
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

    sudo apt-get install build-essential pkg-config libasound2-dev libssl-dev libxkbcommon-dev
    cargo build --release

Nothing starts voice at login on Linux, so run it from your
compositor's session, where Wayland's variables are: `exec voice run`
in sway's config (see [The key on Linux](#the-key-on-linux)).

`voice start` and `voice stop` work against that running voice: `voice
stop` stops it, and `voice dictation on` turns dictation on in it. With
none running, `voice start` says how to start it:

    voice: voice is not running; run `voice run` from your session (`exec voice run` in sway's config)

## Running it

    voice start                 run voice in the background, now and at every login
    voice stop                  stop voice, and no longer start it at login
    voice dictation on|off      turn dictation on or off, now and at every login
    voice status [--json]       show voice and each part: speech's agents and dictation's key
    voice now [--json]          show what voice is doing now: dictating, or which agent speaks
    voice config                change settings
    voice config get [KEY]      print a setting, or every one; --json with the choices
    voice config set KEY VALUE  change a setting
    voice run                   run voice in the foreground

`voice dictation on` runs voice first if it isn't running. `voice
--help` lists every command, and `voice <command> --help` its options.

`voice status` shows voice, with speech under it, then dictation:

    voice: running, v0.1.0, pid 4242
      State: idle
      Not muted
      Agents:
        none connected
      Config: /Users/you/.config/voice/config.toml
    dictation: on
      recogniser  Parakeet Ultra on Core ML
      key         right-command
      now         idle
      dictations  3

While voice is starting, its line says how far it has got, as in
`voice: starting, pid 4242: loading the models`. Dictation waiting for
a grant says which, and how to give it:

    dictation: on, waiting for Accessibility; `voice dictation on` asks for it

With voice stopped, it reads:

    voice: not running; `voice start` starts it
    dictation: off

and names what holds speech's port meanwhile, if anything, such as `port
8642 is held by another service; stop it before voice start`. `voice
start` refuses to start voice over another service on that port.

`voice status --json` prints `{"daemon": ..., "speech": ...}`: voice's
own status, with each part's state, dictation's rows and, on a Mac, the
grants; and speech's raw `/health` response. Each is `null` when it
doesn't answer, and speech is `null` too when another service holds its
port.

`voice now` prints what voice is doing in a few words: `idle`,
`dictating`, `speaking: claude in ~/code/voice` while an agent's reply
plays, or `speaking` for `voice say`. While you dictate, an agent's reply
waits for you, and it reads `dictating, speech waiting`.

`voice now --json` prints it as one line:

    {"n":43,"dictating":false,"speaking":true,"speaker":{"pid":22192,"name":"claude","project":"~/code/voice"}}

`n` counts the changes since voice started, and `speaker` is `null`
while no agent's reply is heard. An agent that names itself (see
[Agents on other machines](#agents-on-other-machines)) carries its
`label` too, `"label":"rig/t3"`, and reads `speaking: claude-code
(rig/t3)`. `voice now --json --after 43` waits
until something has changed since change 43, then prints it, or at
once if it already has. With no change in 5 minutes it prints it as it
stands, so a script or a panel can loop on it instead of asking `voice
status` over and over.

A panel can follow how loud it is too. `ws://127.0.0.1:8642/level` is a
WebSocket that sends `{"level":0.42}`, 0 to 1, about 20 times a second
while you dictate or speech plays, then `{"level":0.00}` once, and
nothing while voice is quiet. It carries the level alone, never the
sound. `voice status --json` gives the port as `speech.port`, and Voice
Menu Bar's window glows a little brighter by it as you dictate.

A panel can show your words as you dictate, too.
`ws://127.0.0.1:8642/words` sends what voice has heard so far,
`{"words":"We split the daemon"}`, all of it each time it changes,
about once a second. As the dictation ends it sends what was typed, put
right where voice heard it again, then `{"words":""}` once.

A cancelled dictation, or one with no speech, sends `{"words":""}`
alone, and nothing comes while you don't dictate. It answers a client on
this machine only, never one through a port `ssh` forwards (see
[Privacy](#privacy)). Voice Menu Bar shows your words by it (see [The
menu bar](#the-menu-bar)).

`voice dictation off` turns dictation off and lets go of its model, the
key and the microphone, while speech runs on. voice remembers which, so
dictation stays on or off as you left it through a restart or a reboot.

`voice stop` stops voice and takes it out of launchd, or Task
Scheduler, and keeps the app and every file: `voice start` brings it
back. Speech has no switch of its own: `voice mute` silences it (see
[Commands](#commands)).

`voice run` runs voice in the foreground, logging to the terminal, with
speech on and dictation if you turned it on: it is what launchd runs.
`voice run speech` and `voice run dictation` run one part alone, for
development, and leave dictation's saved choice as it was.

`voice run dictation` takes `--input <WAV>`, to hear a file from its start
at each dictation instead of the microphone, `--output <FILE>`, to
append what it would type to a file instead of typing it, and
`--no-keys`, to leave the key alone so only `voice key press` and the
like start a dictation. With all 3 it needs no grant.

voice fetches its models itself: speech's English pack and your voice
when it starts, another language's pack the first time it speaks it,
and dictation's model when dictation turns on.

### The menu bar

`scripts/install.sh` also installs Voice Menu Bar, beside Voice.app,
and opens it: the app icon's vintage microphone, in the menu bar. It
sits on top of the commands above and runs them; the icon never changes
to show voice running or speaking.

Its dropdown lists your last 10 dictations, newest first, each on one
line, under "Add to clipboard". Select one to copy it, as `voice history
copy` does. Delete All History, under them, forgets them all, as `voice
history clear` does. There is no list while history is off or empty.

Under them: Mute, or Unmute while agents are muted; Settings…; and
Quit. While voice isn't running, Mute is disabled and a line says so.
In quiet hours, a line above Unmute says when they end, as in "Quiet
hours until 07:00".

Mute lists the last 5 timed mutes you set, here or with `voice mute`,
newest first, filled out with 30 minutes, 1 hour and Until 7:00. Until…
asks for a time of day, and Until unmuted sits under a separator.

Settings opens a window with 4 tabs. General has Launch at login and
says where the settings are saved. Agents has the voice your agents
speak in, with a play button that has it introduce itself, as `p` does
in `voice config`, their volume, and the quiet hours: a checkbox, Mute
agents every day, and the 2 times.

You has a Dictation switch, which turns dictation on or off as `voice
dictation on` and `voice dictation off` do, and dictation's settings
under it, grayed out while it is off. Turning it on fetches dictation's
model first when it is missing; a grant dictation still waits for is
reported under the switch, and `voice dictation on` in a terminal asks
for it.

While you dictate, Voice Menu Bar shows a bar like Spotlight's, a pill
of smoked glass just above the middle of the screen you're on, glowing
softly at its edge, brighter as you speak. Your words run across it on
one line as voice hears them, the oldest sliding off to the left, and it
goes as the dictation ends.

Window, on You, turns it off, and the menu bar then stops asking voice
for your words. It's the menu bar's own setting, not voice's, so `voice
config` doesn't list it.

Those are the same settings and choices as `voice config`, saved to the
same `config.toml`, which voice reads again as it changes. Each change
runs `voice config set` (see [Configuration](#configuration)).

About shows the version, links to the source code and the
acknowledgements (THIRD_PARTY_NOTICES.md) on GitHub, Report an Issue…,
which opens a new GitHub issue, and the MIT License, linked in its
footer.

It runs the `voice` inside the Voice.app beside it, else the one in
`/Applications` or `~/Applications`, then `~/.local/bin/voice` or
Homebrew's. Run from an Applications folder for the first time, it adds
itself to your login items, so it is back after a restart. Launch at
login, in Settings, turns that off, as System Settings > General >
Login Items does, where it is listed as Voice Menu Bar; voice itself
starts at login either way.

Quit, in the dropdown, quits it until the next login.
`scripts/uninstall.sh` and `brew uninstall --cask voice` remove it along
with voice. To remove it alone, run
`~/Applications/Voice\ Menu\ Bar.app/Contents/MacOS/VoiceMenuBar
--unregister`, quit it and delete the app.

It logs that it started, what it ran and what failed, never a
dictation's words: to the terminal when run from one, else to the
system log, which `log show --predicate 'process == "VoiceMenuBar"'
--last 1h` prints.

### In Herdr

voice comes with a mod for Herdr, `voice-speaking`: a card like Herdr's
own notifications that shows in the bottom right corner of its window
while an agent speaks, as in `Claude Code speaking` over `voice / main`,
the agent's space and tab. While no agent speaks, and while you dictate,
it shows nothing and takes no room.

From your voice checkout, copy it into Herdr's mods and open it:

    cp -R integrations/herdr/voice-speaking ~/.config/herdr-app/mods/
    herdr-app do mod.open '{"name":"voice-speaking"}'

Herdr brings it back each time it starts. Click the card to go to the
agent.

Herdr keeps the window for the layout it was opened in. In another
layout, run the second command once more.

It runs `voice now` and `voice status` (see [Running it](#running-it)),
so it needs `voice` on your `PATH`. Copy the folder again after you
update voice.

### Files

| What | Mac | Linux | Windows |
| --- | --- | --- | --- |
| `config.toml`, `vocabulary.txt` | `~/.config/voice` | `$XDG_CONFIG_HOME/voice` | `.config\voice` in your profile |
| speech's stats, `voice.db`; your own voices, `voices`; dictation's `history.txt`; `parts.toml`, whether dictation is on; `mute.json`, a mute you set, and `mutes.json`, the last 5 | `~/.local/share/voice` | `$XDG_DATA_HOME/voice` | `.local\share\voice` in your profile |
| Models, `agents.json` | `~/Library/Caches/voice` | `$XDG_CACHE_HOME/voice` | `%LOCALAPPDATA%\voice\cache` |
| Logs | `~/Library/Logs/voice` | `$XDG_CACHE_HOME/voice/logs` | `%LOCALAPPDATA%\voice\logs` |

On Linux the XDG directories fall back to `~/.config`, `~/.local/share`
and `~/.cache`. On a Mac `$XDG_CONFIG_HOME` and `$XDG_DATA_HOME` are
honored too. voice's socket, `voice.sock`, which the commands reach it
through, is in the cache directory, or on Linux at
`$XDG_RUNTIME_DIR/voice.sock`. As voice starts, it removes models an
older version cached that it no longer uses, and logs each one.

voice in the background logs both parts to one daily file,
`voice.log.<date>`, the last 7 days kept. On a Mac, `voice.launchd.log`
beside it only catches a panic or anything printed before logging
starts, so it stays small.

Everything you set is in `config.toml`. voice reads one variable of its
own, `VOICE_PORT`, which moves speech off 8642, along with every command
that talks to it: a test or a development build uses it to stay clear of
the voice you run.

For a `voice run` in a terminal, `RUST_LOG=debug` logs more of every
part, and `RUST_LOG=say=debug` more of speech alone, leaving the rest at
info. `NO_COLOR` keeps the wordmark in `voice --help` and `voice config`
plain and still.

## Agents

Your agents speak through voice's MCP server, in Kyutai's Pocket TTS
and one of 21 voices or one of your own. It asks for no permissions: it
plays audio and answers on a local port, and that is all it does.

On a Mac, Pocket runs through Core ML, its flow on the Neural Engine: a
second of speech takes about 140 ms to make and 120 ms of processor
time. With English loaded it holds about 620 MB, and each other
language adds about 480 MB once it has been spoken. Elsewhere, ONNX
Runtime runs it on the CPU.

### Agent integrations

voice serves one MCP server, named `voice`, at
`http://127.0.0.1:8642/mcp` (streamable HTTP), with one tool, `say`.
Register it with your agent once voice is running.

An agent can connect while voice is still starting. What it says while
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
line of a server's instructions. voice gives Pi the instructions in the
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

The instructions ask the agent to speak first in every turn: a sentence
or two when it knows the answer, one short sentence when it is about to
work, and then once more at the end, with what it came to. It speaks in your
language when voice speaks it and in English otherwise (see
[Other languages](#other-languages)), in one character whatever the
voice: by default upbeat and dry at once, every problem fixable and
every win celebrated. You can write your own (see
[Configuration](#configuration)). Models drift now and then, and
nothing enforces it.

Not yet: Cursor, and the ChatGPT desktop app, which does not speak.

### Agents on other machines

An agent on a machine you SSH into can use voice too. Forward its port
back to your Mac when you connect:

    ssh -R 8642:127.0.0.1:8642 workbox

On that machine, `127.0.0.1:8642` now reaches voice, so register it
there exactly as on the Mac, with the same URL. Speech plays through the
Mac. voice accepts the connection because it arrives from your own
`ssh`.

To make it permanent, put the forward in `~/.ssh/config` under that
host:

    Host workbox
        RemoteForward 8642 127.0.0.1:8642

voice sees your `ssh` process, not the agents behind it. To tell them
apart, have each name itself with an `X-Voice-Agent` header, any short
text that tells your agents apart. voice then lists each by its own
client's name and that label, as in `claude-code (rig/t3) — Charles`,
and gives each its own turn. Claude Code fills in variables in a
header as each session starts, so in Herdr, where `HC_TERMINAL_ID` names
each terminal, register it on that machine with:

    claude mcp add -s user --transport http voice http://127.0.0.1:8642/mcp --header 'X-Voice-Agent: rig/${HC_TERMINAL_ID}'

The single quotes leave `${HC_TERMINAL_ID}` for Claude Code to fill in.
Pi does the same:

    pi mcp add voice --url http://127.0.0.1:8642/mcp --exposure direct --header 'X-Voice-Agent=rig/${HC_TERMINAL_ID}'

Codex takes a header's whole value from a variable, so its label is the
bare terminal id. Its entry in `~/.codex/config.toml` then reads:

    [mcp_servers.voice]
    url = "http://127.0.0.1:8642/mcp"
    env_http_headers = { "X-Voice-Agent" = "HC_TERMINAL_ID" }

Antigravity's plugin sends headers as written, so its agents can't
label themselves one by one. Herdr's voice mod finds a labelled agent
by its terminal's address, `rig/t3`, or else by one ending in `/t3`.

An agent with no label is listed as before: `voice status` may show it
as `ssh`, and its project's voice follows the directory you ran `ssh`
from. One with a label there has no project.

voice can't tell when a labelled agent there ends, so `voice status`
lists it while voice has heard from it in the last 10 minutes, and again
as soon as it next speaks.

One caution: on a shared machine, anyone who can reach its
`localhost:8642` can use your voice while the session is open: make it
speak, mute it or stop it, and read what `voice status` shows. They
can't read what you dictate: voice sends your words to no connection
that comes through `ssh`.

### Commands

    voice say TEXT...    speak text, to audition a voice
    voice clone NAME     make a voice of your own from a recording
    voice hush           stop what is being said, and drop what is queued
    voice mute [WHEN]    silence agents for 30m, 1h, ..., until 7:00, or until unmuted
    voice unmute         let agents speak again

`voice say` takes `--voice ID` and `--language CODE` over your
settings. `voice hush` is the one to bind to a key: it cuts an agent
off mid-sentence, and the next thing an agent says plays as usual.

### Configuration

`voice config` opens a settings screen. Enter opens a picker for the
setting under the cursor, Enter again saves the choice, and Esc goes
back without saving.

Voices are listed by name under the language their source gives each,
with its id beside it; ←→ move the volume slider, and `p` plays a preview.
In Quiet hours, ←→ choose the start or the end, ↑↓ move it by 15
minutes, and ⌫ turns them off. Tab moves
between its tabs: Agents, Project, Per agent, You, Status and Stats.

It saves to `~/.config/voice/config.toml` (or under
`$XDG_CONFIG_HOME`), which you can also edit by hand. Your agents'
settings sit under `[speech]`:

    [speech]
    voice = "charles"   # a voice id, as voice config lists them
    volume = 0.8        # 0.1 to 1.0, under your computer's volume
    quiet_hours = "off" # or hours when agents are muted, as "22:00-07:00"
    # character = "..." # how your agents sound, in up to 500 characters

Those are the defaults.

These are the voices, under the language Kyutai lists each in. Every
voice speaks every language voice speaks (see
[Other languages](#other-languages)).

| Language | Female | Male |
| --- | --- | --- |
| English | `alba`, `anna`, `azelma`, `eponine`, `eve`, `fantine`, `jane`, `mary`, `vera` | `charles`, `george`, `javert`, `marius`, `michael`, `paul` |
| French | `estelle` | |
| German | | `juergen` |
| Spanish | `lola` | |
| Portuguese | | `rafael` |
| Italian | | `giovanni` |
| Dutch | | `daan` |

voice reads the file again when it changes, so a change applies from the
next reply without a restart. A new voice downloads when it first
speaks, up to 8 MB.

`quiet_hours` mutes your agents in the same hours every day, by your
computer's clock, over midnight when the end is the earlier time:

    $ voice config set speech.quiet_hours 22:00-07:00
    $ voice status
    voice: running, v0.1.0, pid 4242
      State: idle
      Quiet hours until 07:00

From 22:00 they mute as `voice mute 7:00` would: speech in progress
stops, and `say` keeps succeeding but plays nothing. `voice unmute` in quiet
hours lets agents speak until the next ones begin, and leaves the
setting as it is. A mute that ends later than they do keeps going, and
one that ends in them gives way to them. `voice config set
speech.quiet_hours off` ends them.

`character` replaces the character agents speak in, which by default
is upbeat and dry at once. It's for tinkering: the default is the one
the instructions are tested with, so no settings screen offers it, and
`voice config set speech.character "..."` or the file sets it. An agent is
told it as it connects, so restart an agent to hear a change. Left out,
empty, or the default again, the default stands.

A bad value or an unknown key is logged and ignored, and a number out
of range is moved to the nearest limit. A file that is not valid TOML is
logged and not used: voice keeps the settings it had, or the defaults
when it starts.

`voice config get` and `voice config set KEY VALUE` read and write the
same file without the screen, one setting at a time. The keys are
speech's, `speech.voice`, `speech.volume`, `speech.quiet_hours` and
`speech.character`, then
dictation's: `dictation.key`, `dictation.language`, `dictation.sounds`,
`dictation.background.volume`, `dictation.fix` (on a Mac) and
`dictation.history`. `voice config get` alone lists them as TOML:

    speech.voice = "charles"
    speech.volume = 0.8
    speech.quiet_hours = "off"
    speech.character = "Upbeat and dry at once: every problem is fixable, and every win gets celebrated out loud. Treat a disaster as a mild inconvenience, and let the odd deadpan aside do the work."
    dictation.key = "right-command"
    dictation.language = "english"
    dictation.sounds = true
    dictation.background.volume = 50
    dictation.fix = true
    dictation.history = true

`voice config get speech.volume` prints `0.8` alone. `--json` prints
JSON instead, with each setting's help and its choices or range, every
voice among them, for scripts and the menu bar app.

`voice config set` refuses a value a setting can't take and leaves the
file alone:

    voice: speech.volume: 2.0 is outside 0.1 to 1.0

`voice status` shows the file voice watches as `Config`. If
`$XDG_CONFIG_HOME` differs between the shell that started voice and the
one running `voice config`, they read different files; `voice
config` warns when voice watches another file than the one on screen.

The Status and Stats tabs are read-only. Status shows voice and its
parts, the connected agents, the config file and the cached models; a
language's pack reads `fetched when first spoken` until it is. Stats
shows a heatmap of replies over the last year, and reply, listening and
streak figures, overall and per agent; `r` cycles All time, Last 7 days
and Last 30 days.

### Your own voices

A voice of your own is a folder in `~/.local/share/voice/voices` (or
under `$XDG_DATA_HOME`), named by its id. `voice clone` makes one (see
[Cloning your voice](#cloning-your-voice)), and `voice config` lists it
after the languages, under Your voices.

The folder holds `latents.safetensors`, what Mimi's encoder heard in
your recording, and a state for each language, named by its pack:
`english_2026-10.safetensors`, `french.safetensors`,
`german.safetensors`, `spanish.safetensors`, `portuguese.safetensors`,
`italian.safetensors` and `dutch.safetensors`. A state is about 12 MB.

Name it wherever a voice goes, for you, a project or an agent:

    [speech]
    voice = "charles"

    [projects."~/code/website"]
    voice = "me"

voice looks in the folder when it starts, each time `config.toml`
changes and when it is asked for a voice it does not know, so a voice
made while voice runs can be named at once. An id is 1 to 32
lower-case letters, digits and hyphens, a letter first, and no built-in
voice's; a folder named otherwise is skipped, with a warning in the log.

The first time an agent speaks a language the voice has no state for,
voice makes one from the latents, after fetching 66 KB of that
language's model, and keeps it in the folder. A folder without latents
speaks such a language in `charles` instead, with a line in the log.

### Cloning your voice

    voice clone NAME [--from WAV]

makes a voice of your own, named NAME, from a recording. Without
`--from`, voice prints a passage, counts down from 3, records you
reading it for 10 s, and makes the voice:

    Clone only your own voice, or one you have explicit consent to use (Kyutai's terms).

    Read this aloud once recording starts:

    Here is a short passage to read in your normal voice, at your own pace. The morning train was late again, so I walked along the river and watched the rowers pass under the bridge.

    Recording in 3
    2
    1
    recording… 10 of 10 s
    encoding 9.6 s of speech
    English's state made
    `me` is yours: pick it in `voice config`, or set it with `voice config set speech.voice me`, and hear it with `voice say --voice me hello`; other languages are made the first time an agent speaks them.

It makes a state for each language whose pack is in the cache, and the
others the first time an agent speaks them (see
[Your own voices](#your-own-voices)). Cloning a name again replaces
that voice, and agents speak in the new one from their next sentence.

`--from` takes a WAV file instead, of any rate, channels and bit depth.
voice uses up to its first 10 s, cut back to end on a pause, and needs
at least 5 s of speech:

    voice: the prompt is 3.2 s; 5 s to 10 s of speech are needed

10 s is about the length of Kyutai's own voices; from 20 s, Kyutai's
Spanish model ends a sentence at its semicolon, and its Portuguese one
at times.

A recording with nothing in it louder than -50 dBFS, as from a muted
microphone, is refused too:

    voice: nothing was heard: check the microphone, or the file

Kyutai's terms forbid cloning a voice without explicit and lawful
consent (quoted in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)),
which is why `voice clone` prints that first line before it records or
reads anything.

Mimi's encoder, the model that hears the recording, is in Kyutai's
gated repository. Before your first clone, accept Kyutai's terms at
https://huggingface.co/kyutai/pocket-tts and log in with Hugging Face's
`hf` CLI:

    hf auth login

voice reads the token from `HF_TOKEN`, else from the file
`HF_TOKEN_PATH` names, else from the file `hf` keeps it in,
`$HF_HOME/token` or `~/.cache/huggingface/token`. It sends it to
Hugging Face alone, on curl's standard input rather than a command
line, and never shows or logs it. Without a token, a first clone stops
before it records or reads anything; before you accept the terms, it
stops once it has your recording. Either way it says:

    voice: the weights with voice cloning are gated: accept Kyutai's terms at https://huggingface.co/kyutai/pocket-tts and run `hf auth login`, then try again

The first clone fetches the encoder into the cache (see
[Files](#files)), in `pocket-tts-encoder`: 18.4 MB of Kyutai's gated weights, with your
token, and 1 MB of the open ones. Each language also needs 66 KB of its
own model, fetched into `pocket-tts-clone` without a token the first
time a voice of yours needs it. Nothing goes the other way: the
recording and the voice made of it stay on your machine.

Recording needs voice running and, on a Mac, the Microphone grant
`voice dictation on` asks for, though dictation itself may be off;
`voice clone` checks both before it counts down. As a dictation does, it
stops what an agent is saying and turns the Mac's sound down while it
records, and agents stay quiet until it is done; while a dictation
runs, it says a dictation is already running. `--from` needs neither
voice nor the grant.

On a Mac with all 7 languages' packs fetched, a clone takes about 20 s:
1 to 2 s to hear the recording, and the rest to load each pack and make
its state.

A voice cloned from 10 s of speech reads 10 English sentences with
0.6% of their words misheard by dictation's Parakeet TDT v3, as does the
state Kyutai's own package makes of the same 10 s. voice's encoder makes
the same latents as Kyutai's PyTorch, to within a millionth of their
level.

### Per project

Agents working in a directory can sound different. Give it an entry in
the same `config.toml`:

    [speech]
    voice = "charles"

    [projects."~/code/website"]
    voice = "estelle"

An entry sets `voice`, and can list a `vocabulary` of the project's own
(see [Vocabulary](#a-projects-own)). Volume is user-wide, and an entry
that sets it, or anything else, is warned about and ignored.

The directory starts with `~/` or `/` and covers everything under it,
so subfolders and worktrees inside the repository count; a worktree
elsewhere needs its own entry. When entries nest, the nearest directory
wins.

Agents in 2 different repositories can speak in different voices. If
an entry's voice fails to download, the one voice started with speaks
instead.

Run `voice config` inside a project and its Project tab edits the
nearest entry, else one for the repository's root. Its Voice row reads
`default (Charles)`, or whichever voice is yours, while the entry
leaves it out; setting it writes the entry, and ⌫ sets it back to
default. `voice status` shows each agent's voice and project directory.

### Per agent

An agent can sound the same wherever it works. Give it an entry keyed by
its name, exactly as `voice status` shows it (the MCP client name, else
the command's, else its process name):

    [speech]
    voice = "charles"

    [agents.codex]
    voice = "george"

    [agents.claude]
    voice = "alba"

An entry sets `voice`, by the same rules as a project's, and is not
nested inside one. Precedence: the agent's own entry, then its
project's, then yours.

The Per agent tab in `voice config` lists the agents connected now and any
named in the file, those not connected dim. Enter opens one's Voice
row, which works like a project's, and Esc goes back to the list.

### Other languages

Agents speak in the language you write in when voice speaks it, and in
English otherwise: the instructions have them pass the language's code
to `say` as `language`, and the written reply stays in the
conversation's language. `voice say --language es` does the same from
the command line.

voice speaks 7 languages, each from a Pocket TTS pack of its own,
Kyutai's model of that language. Every voice speaks each of them:
`charles` speaks German with an English speaker's accent, `juergen` with
his own. Portuguese is Brazilian.

The first time an agent speaks a language other than English, voice
fetches its pack in the background, about 360 MB on a Mac and 170 MB
elsewhere. Until it is there, what is said in that language is left
unspoken, and the written reply carries on; a fetch that fails is tried
again 10 minutes later.

A pack other than English's that goes 15 minutes unspoken is unloaded,
to free its memory. Its files stay in the cache, so the next time that
language is spoken it loads from there, without a fetch.

The table shows how many words dictation's Parakeet TDT v3, its model
for any language, mishears when voice speaks each language's test
sentences, as the round trips hold them: everyday ones, and hard ones
with versions, acronyms and numbers, in the voice named, through Core ML
on a Mac and through ONNX Runtime elsewhere, as measured on Linux. Much
of what goes wrong is English jargon, such as API and JSON, in another
language.

| Language   | Code | Voice      | Everyday, Mac | Hard, Mac | Everyday, elsewhere | Hard, elsewhere |
|------------|------|------------|---------------|-----------|---------------------|-----------------|
| English    | `en` | `charles`  | 3.0%          | 3.6%      | 1.6%                | 3.2%            |
| French     | `fr` | `estelle`  | 2.5%          | 3.1%      | 2.5%                | 2.4%            |
| German     | `de` | `juergen`  | 1.8%          | 3.2%      | 1.8%                | 9.7%            |
| Spanish    | `es` | `lola`     | 0%            | 2.7%      | 1.4%                | 2.7%            |
| Portuguese | `pt` | `rafael`   | 1.4%          | 12.9%     | 2.4%                | 14.6%           |
| Italian    | `it` | `giovanni` | 0.8%          | 10.6%     | 3.8%                | 7.7%            |
| Dutch      | `nl` | `daan`     | 1.0%          | 10.4%     | 2.7%                | 7.4%            |

### Behavior

- `say` returns at once and the audio plays in the background, a
  sentence at a time: a reply starts as soon as its first sentence is
  synthesized, the next made while it plays, and its sentences play
  400 ms apart. Consecutive calls play in order, and a reply that
  follows another agent's, or another session's, waits 800 ms, so you
  hear a new speaker start.
- `voice hush` stops speech in progress and clears the queue. Nothing is
  muted: the next `say` plays.
- `voice mute` silences agents, for when other sound should play
  instead: speech in progress stops, and `say` keeps succeeding but
  plays nothing until `voice unmute`. `voice mute 1h` unmutes by itself
  after the hour, and `voice mute 7:00` the next time the clock reads
  7:00, today or tomorrow; `23:30`, `7am` and `7:30pm` work too. A mute
  holds through voice restarting. `voice status` shows it, with how long
  is left for a span, as in `Muted, 25 min left`, or the time it ends,
  as in `Muted until 07:00`, or `Quiet hours until 07:00` in the quiet
  hours you set (see [Configuration](#configuration)). `voice say` still
  plays. The last 5 timed
  mutes you set are kept in `mutes.json`, for the menu bar's Mute.
- Agents only reconnect on their next request, so voice remembers them
  across restarts in `agents.json` in the cache. An agent that exits is
  forgotten within 2 s.
- voice reads digits as words itself in French, German, Spanish,
  Portuguese, Italian and Dutch, whose packs read them astray, and
  leaves English's to Pocket, which reads them well.
- A word your vocabulary respells is said as the respelling (see
  [Vocabulary](#vocabulary)); any other is read as Pocket reads it.
- Nothing on screen while it speaks. The log is there if you need it.

## You

voice types what you say into whatever has focus, once you stop.
NVIDIA's Parakeet hears you, on your own machine: on a Mac it runs on
the Neural Engine through Core ML, elsewhere on the CPU through ONNX
Runtime.

On a Mac, Parakeet Ultra hears you, Moondream's post-trained Parakeet
TDT v3. It hears 25 European languages, English, French, German,
Spanish, Swedish and Ukrainian among them, and tells them apart itself,
so there is no list to pick from. On clean English it mishears about
1.5% of words.

Elsewhere it hears English unless you set `language = "any"` (see
[Settings](#settings)). English is heard by Parakeet Unified, which was
made to stream: on clean English it mishears about 2% of words. Any
language is heard by Parakeet TDT v3, which hears the same 25
languages. It was made to hear whole recordings, so it mishears English
a little more, about 4% of words.

It does nothing else. It doesn't rewrite what you said, format it, or
read your screen: an agent reads a misheard word in context, and for the
names it can't know there is a short list (see
[Vocabulary](#vocabulary)).

### The key

The key is Right Command unless you set another.

- Hold it for half a second or more while you speak, and let go to
  stop.
- Tap it and speak. Tap again to stop, or it stops after 2 minutes of
  silence.

Either way nothing is typed while you speak. Your words are typed
once, about 0.4 seconds after you stop. A long pause doesn't lose the
word after it: voice hears its first 2.5 seconds and its last 0.3, and
skips the rest.

voice hears 0.3 seconds past the stop, and while you're still talking,
on until you stop, up to 0.8 seconds, so a word you're still finishing
as you let go isn't cut off. The stop sound still plays at once, and
voice doesn't take it for you talking.

On a Mac, voice hears a dictation twice: as you speak, for the words
shown meanwhile, and again whole once it ends, each word with
everything after it in view, which is what's typed. Up to 15 seconds
that takes under 0.1 seconds; a longer one is heard in pieces of up to
15 seconds, each cut where you pause, about 0.3 seconds for a minute.

A sentence said over 2 presses comes out as 2: the first ends with a
full stop and the second starts with a capital. So a dictation that
starts within 10 seconds of the last one is also heard after it, the 2
as one stretch, if together they fit the 15 seconds. Where the sentence
runs on, voice takes back the first's full stop and types the second
without its capital, unless the word is a name. Where it hears 2
sentences, or isn't sure, the second is typed as it is.

It joins nothing if you pressed another key or clicked since the first
was typed, or if another window is in front. `fix = false` under
`[dictation]` turns both off, and a dictation is typed as it was heard
while you spoke.

- Esc cancels: nothing is typed, and Esc doesn't reach the agent.
- Pressed with another key, as in ⌘C, the key is a shortcut: you hear
  the start sound, as the key goes down, but nothing is typed.

With `fn` as the key, set System Settings > Keyboard > "Press 🌐 key to"
to "Do Nothing", or macOS opens its own picker as well.

If another app is in front by the time you stop, or a password field
has the keyboard, nothing is typed. A dictation ends with a space, so
the next one follows on.

Pressing the key holds what agents say next, and once the press is a
dictation rather than a shortcut, it stops what an agent is saying, as
`voice hush` does, so speech never talks over you. What agents say while
you dictate waits, and plays in order once the dictation ends; `voice
hush` drops it.

### Settings

Dictation's settings are in the same `config.toml`, under
`[dictation]`, and on the You tab of `voice config`. These are the
defaults:

    [dictation]
    key = "right-command"   # right-option, right-control, right-shift, fn, f13 to f19
    language = "english"    # or "any", any of 25 languages
    sounds = true           # a soft note as a dictation starts, a lower one as it stops
    background.volume = 50  # the Mac's other sound while you dictate, as a percentage of yours
    fix = true              # on a Mac: hear a dictation again as it ends, and fix it before it is typed
    history = true          # keep the last 10 dictations

`background.volume` is how loud the Mac's other sound plays while you
dictate, as a percentage of your volume; it doesn't touch the
microphone. As you press the key, the sound fades down to it, so an
agent speaking aloud, or music, neither talks over you nor reaches the
microphone. It fades back up as you stop, before the stop sound, unless
you changed it meanwhile.

A `background.volume` of 0 mutes it, and 100 leaves it alone. Linux
and Windows leave it alone for now. voice also reads it as a table of
its own, `[dictation.background]`, with `volume = 50` in it.

On a Mac one model, Parakeet Ultra, about 630 MB, hears both
languages, and hears a dictation again with `fix` on, fetching nothing
more. Elsewhere `language` picks the model, and only that one is
fetched: Unified for `"english"`, about 660 MB, or v3 for `"any"`,
about 670 MB. Changing it starts dictation again with the other model,
fetching it first if it isn't there yet.

A change applies in place: voice reads the file again within 2 seconds
and starts dictation again with the new settings, once any dictation
in progress has ended, while your agents carry on. `voice config`
restarts nothing. A bad value is logged and its default used.

### History

voice keeps your last 10 dictations, as it typed them, and those it
didn't type because another window was in front.

    voice history [--json]   the last 10 dictations, newest first and numbered
    voice history copy [N]   copy the last dictation to the clipboard, or the Nth
    voice history clear      forget them all

They are kept in `~/.local/share/voice/history.txt` (or under
`$XDG_DATA_HOME`), readable by you alone, until newer ones push them
out. A dictation canceled with Esc is not kept. `history = false`
keeps none and forgets those kept.

`voice history --json` prints them as JSON instead, one object each with
the number `voice history copy` takes, the time in Unix seconds, how
long ago that was and the text:

    [{"number":1,"at":1761580000,"ago":"4 min ago","text":"the words"}]

### Transcribing

    voice transcribe

hears you once and prints what you said as you say it, instead of
typing it. Enter stops it, as a second tap of the key would, and so do
Ctrl+C and 2 minutes of silence.

Nothing is typed anywhere: the words go only to your terminal, over
voice's socket, and are never logged. Otherwise it is a dictation like
any other: it stops what an agent is saying, plays the sounds, and is
kept in history if history is on.

It needs dictation on, and says so when it isn't: `voice dictation on`
turns it on. While another dictation runs, it says a dictation is
already running.

    voice transcribe WAV [--timings] [--chunk-ms MS]

hears a WAV file instead, as dictation would, and prints the text; voice
needn't be running. `--timings` adds, on stderr, how fast it heard, how
long the model took to load and warm up, and how long after the audio
ended the last words came. `--chunk-ms` is how much audio is pushed at a
time, 80 ms as a microphone would deliver it.

### The key on Linux

Wayland lets no app see global keys, so bind one in your compositor to
`voice key`, which reaches voice over its socket:

    voice key press|release|toggle|cancel    press, release, tap or cancel dictation's key

`toggle` taps the key, starting a dictation or stopping the one
running, and `cancel` cancels one, as Esc does. Run voice from the
compositor's session, and turn dictation on in it once with `voice
dictation on`. In sway:

    exec voice run
    bindsym --no-repeat F9 exec voice key press
    bindsym --release F9 exec voice key release

voice types through the compositor's virtual keyboard (sway, Hyprland),
a keyboard of its own with a keymap for each burst, an input method such
as fcitx5 in between or not; or through X11. Wayland doesn't say which
app is in front, so a dictation is typed into whichever is when you
stop.

Hyprland matches its binds against the modifiers held on any keyboard,
so a Super still down after Super+D would turn the letters voice types
into shortcuts: Super+W closes the window. Before each burst, voice has
Hyprland match no bind against its keyboard, `hl-virtual-keyboard-voice`,
over Hyprland's socket, so Super+D goes on working while it types. The
release needs 3 flags: it ignores modifiers, so it fires whichever key
comes up first; it is transparent, or Hyprland would drop it once Super
came up before D; and it is non-consuming, so a plain d still reaches
apps. voice ignores a release with no dictation on. In `hyprland.conf`:

    exec-once = voice run
    bind = SUPER, D, exec, voice key press
    bindrtin = SUPER, D, exec, voice key release

Or in Omarchy's `~/.config/hypr/bindings.lua`, whose `o.bind_hold` sets
those flags and runs the release only after its own press:

    o.bind_hold("SUPER + D", "Start dictation", "voice key press", "Stop dictation", "voice key release")

Hold Super+D and speak, or tap it to start and tap again to stop. Should
voice's log say Hyprland did not exempt its keyboard, declare the rule
yourself, in `hyprland.conf`:

    device {
        name = hl-virtual-keyboard-voice
        keybinds = false
    }

or in Lua:

    hl.device({ name = "hl-virtual-keyboard-voice", keybinds = false })

### The key on Windows

voice watches its key with a keyboard hook, so it needs no binding:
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
    nginx: engine x
    Ghostty, Zustand

With several terms before a colon, as in `Ghostty, Herdr: herder`, the
ways after it are the last term's. Lines starting with `#` are comments,
and only the first 200 terms count.

Speech says a term as the first way after its colon. Dictation types
the term wherever it hears the term itself, or any of its ways, as whole
words, whatever their case. A term with nothing after it changes
nothing for speech. In English on a Mac, dictation hears for it: where
what it heard looks or sounds like the term, it scores the term against
those words on the audio, and types the term when it comes close
enough. Elsewhere, such a term helps dictation only by its spelling.

For speech, a respelling such as `meez` is what it speaks: wherever the
term stands as a word of its own, in any case, speech reads the
respelling in its place, in every language. A respelling is plain words,
so `nginx: engine x` is said as those 2 words.

In English, speech already respells 27 words Pocket gets wrong on its
own, such as tmux, OAuth and stdin, which it says as "tee mux",
"oh-auth" and "standard in". It also respells a few words said 2 ways
where Pocket picks the wrong one, telling the sense by each word's part
of speech: live as in "go live", verbs such as record, separate and
estimate, as in "Record a clip", read as in "have a read", and minute
as in tiny after is or are.
A line of yours for one of them wins.

A capitalised word inside a sentence, as in "the Plugins tab", is read
as its lowercase where Pocket knows that better. A word in capitals or
with one inside, such as API or LiveView, is read as written.

A pronunciation is for a single word in letters. On a term with digits
such as `k8s`, speech ignores it and logs a warning naming the term, once
each time it reads the file again. On a term of several words it is
ignored quietly (logged at debug): `Claude Code: cloud code` is
dictation's line, and leaves speech as it was.

Phonemes between slashes, as in `nginx: /ˌɛnʤɪnˈɛks/`, are no longer
spoken: Pocket reads text alone, so speech skips them, with one line in
the log at debug, and reads the term as written. Respell the word
instead.

For dictation, the other ways are what Parakeet mishears the term as,
and what a Mac hearing English still needs for a name it cannot spell
at all, like Herdr. A real word you also say, like "herder", is
replaced too, so list only names with no English look-alike. Phonemes,
and ways with punctuation in them, are never heard. A way of several
words, as in `Claude Code: cloud code`, is put right only when said
without a pause.

A way that starts with `~` is a real word the term is misheard as:

    Gülsu: goolsu, ~girls

Dictation never replaces it outright, so "girls" said for real stays
"girls". On a Mac, where it hears "girls" it scores Gülsu on the same
audio, as it does for words that look or sound like the term, and types
the name only when that comes close enough. Where Parakeet is sure of
the word, the word stands, and it usually is, so expect this to help
rarely. Speech passes such a way over.

On a Mac, dictation compares letters without their accents, so Gülsu is
heard where Parakeet writes Gulsu, Galsu or Kulsu, with no line for
each. The term is typed as you wrote it, even with a letter Parakeet
can't write, like İ or ğ.

Speech checks the file each time it speaks and dictation reads it each
time you dictate, so an edit needs no restart. `voice status --json`
shows how many terms say how they are pronounced, as
`vocabulary_pronunciations`.

### A project's own

A project can list terms of its own, in its entry in `config.toml` (see
[Per project](#per-project)):

    [projects."~/code/website"]
    vocabulary = [
      "Gülsu: goolsu, ~girls",
      "Zustand",
    ]

Each string is a line as `vocabulary.txt` holds one. The agents working
in that directory are spoken with them, and a dictation is heard with
them when the app in front works there or under it. Anywhere else they
change nothing.

They go before your own vocabulary. Where both list a term, or a way of
hearing a word, the project's stands, and its terms come first among
the 200 that count and the 64 a Mac scores on the audio.

On a Mac, dictation finds the directory as it starts, from the window
in front: the document the window names, as Terminal names its shell's
directory and an editor its open file, or in Herdr the directory of the
focused terminal. Herdr takes about 20 ms to answer and gets 150 ms at
most; a window that names nothing, a terminal on another machine, and
Linux and Windows leave a dictation with your vocabulary alone.

To ask Herdr, voice runs Herdr's own commands, and only where they are
signed by Herdr's developer: whatever voice runs can use the microphone
as voice can.

It is a list in `config.toml` and not a file in the repository, so a
repository you clone cannot change what you type. There is no command
for it: you, or an agent, add a line to the list.

## Privacy

Everything runs on your machine. Pocket TTS speaks and Parakeet hears
there, and nothing said, typed or spoken leaves it or is written to the
logs.

The only network traffic is fetching the models from Hugging Face, each
once: Pocket's English pack and your voice on the first start, another
language's pack the first time it is spoken, a voice the first time it
speaks, and Parakeet on the first `voice dictation on`, for the
language dictation is set to. `voice clone`
adds Mimi's encoder on the first clone, and 66 KB of each language's
model the first time a voice of yours needs it.

On a Mac, voice holds the Microphone and Accessibility for dictation,
and the Microphone for `voice clone`'s recording too; speech uses
neither. It checks them without asking, and asks macOS for them only
when `voice dictation on` tells it to, never on its own.

`voice clone` reads your Hugging Face token to fetch the encoder, and
sends it to Hugging Face alone, never on a command line, in the log or
on screen.

Its recording is kept nowhere: it goes from voice to the command over
the socket, and voice writes only the latents Mimi's encoder hears in
it, and the states made of them, to the voice's folder, readable by you
alone. The log says only that voice recorded, and for how long.

The fact that an agent replied is kept for 7 days and then deleted
outright: when, how long it played, in what voice and language, and how
many characters. An agent's own words are never kept as text at all.

Daily totals, never text, are kept indefinitely, for the Stats tab in
`voice config`. The replies and the totals live in one SQLite database,
`voice.db`, under `$XDG_DATA_HOME/voice` (`~/.local/share/voice` by
default; mode 0600, its directory 0700).

voice keeps your last 10 dictations, unless you turn that off (see
[History](#history)). voice's socket answers only you.

What you dictate goes, as voice hears it, to a panel of your own that
asks for it on `/words`, as Voice Menu Bar does (see [Running
it](#running-it)), and only on this machine: never through a port `ssh`
forwards, nor to a process voice can't name. voice holds the last of
your words in memory only while such a panel listens, and keeps them
nowhere.

Speech's local server only answers your own processes. It binds to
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

does the same, quits Voice Menu Bar and takes it out of your login
items, then removes both apps and `~/.local/bin/voice` and lists what
it kept, with sizes: your config, data, models and logs. Delete those
directories to remove them too.

With Homebrew, `brew uninstall --cask voice` takes voice out of launchd
and removes both apps, and `brew uninstall --zap --cask voice` removes
those directories as well.

## Credits

The idea of agents speaking comes from [PerIPan](https://github.com/PerIPan)'s
[OpenWhisperer](https://github.com/PerIPan/OpenWhisperer). The
tap-or-hold key follows VoiceInk's hybrid mode.

[Pocket TTS](https://huggingface.co/kyutai/pocket-tts-without-voice-cloning)
is Kyutai's, under CC BY 4.0, with terms in its model card that forbid,
among other things, voice impersonation or cloning without consent and
passing speech off as a real recording (quoted in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)). voice speaks Kyutai's
6-layer model of each language, from lineofflight's conversions:
[pocket-tts-coreml](https://huggingface.co/lineofflight/pocket-tts-coreml)
on a Mac, made with FluidInference's
[mobius](https://github.com/FluidInference/mobius) recipe (Apache-2.0),
and [pocket-tts-onnx](https://huggingface.co/lineofflight/pocket-tts-onnx)
elsewhere, made with lomotron's
[pocket-tts-onnx-export](https://github.com/lomotron/pocket-tts-onnx-export)
(MIT). voice runs them as [FluidAudio](https://github.com/FluidInference/FluidAudio)'s
Swift runs Pocket (Apache-2.0), and as KevinAHM's
[pocket-tts-onnx](https://huggingface.co/KevinAHM/pocket-tts-onnx) runs
its bundles (Apache-2.0).

The 21 voices are Kyutai's, and only those under CC BY 4.0 or CC0
ship: 12 speakers from VCTK, `alba` from Alba MacKenna, `marius` and
`javert` from Kyutai's voice donations, `estelle` from Unmute, `lola` and
`giovanni` from Common Voice, and `daan` from CML-TTS. Kyutai states no
source for `juergen` or `rafael`, which it offers under CC BY 4.0.

`voice clone` hears a recording through Mimi's encoder, from Kyutai's
gated [pocket-tts](https://huggingface.co/kyutai/pocket-tts), which it
fetches with your own token under Kyutai's terms. The encoder is ported
to Rust from Kyutai's
[pocket-tts package](https://github.com/kyutai-labs/pocket-tts) (MIT).

[Parakeet Unified](https://huggingface.co/nvidia/parakeet-unified-en-0.6b)
is NVIDIA's (NVIDIA Open Model License), on a Mac in FluidInference's
Core ML conversion,
[parakeet-unified-en-0.6b-coreml](https://huggingface.co/FluidInference/parakeet-unified-en-0.6b-coreml),
and elsewhere in bobNight's ONNX export,
[parakeet-unified-en-0.6b-onnx](https://huggingface.co/bobNight/parakeet-unified-en-0.6b-onnx),
run by [parakeet-rs](https://github.com/altunenes/parakeet-rs) (MIT or
Apache-2.0).

[Parakeet TDT v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) is
NVIDIA's (CC BY 4.0), on a Mac in FluidInference's Core ML conversion,
[parakeet-tdt-0.6b-v3-coreml](https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml),
and elsewhere in istupakov's ONNX export,
[parakeet-tdt-0.6b-v3-onnx](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx),
run as [onnx-asr](https://github.com/istupakov/onnx-asr) runs it. The
streaming code of both models ported to Rust is FluidAudio's. The tests
hear speech back through dictation's own Parakeet TDT v3.

[Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) is
Moondream's post-trained Parakeet TDT v3 (CC BY 4.0), on a Mac in
FluidInference's Core ML conversion,
[parakeet-ultra-coreml](https://huggingface.co/FluidInference/parakeet-ultra-coreml),
run as v3 is.

The icon is made from a photo by Holger Ellgaard (CC BY-SA 3.0), and
shared under that license.

Every model's and native library's license is in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), which also says where
none is stated; `scripts/notices.sh` adds every Rust crate's. voice
itself is MIT-licensed ([LICENSE](LICENSE)).

## Development

    cargo test --workspace                                      # no hardware or models needed
    cargo test --release -p say --test spanish -- --ignored     # a language's round trip, with the models
    cargo test --release -p say --test clone -- --ignored       # a clone of a 10 s prompt, heard beside Kyutai's
    cargo test --release -p say --lib tts::pocket -- --ignored --test-threads=1
                                                                # Pocket's own checks, on the packs in the cache
    cargo test --release -p listen --test coreml -- --ignored   # dictation's recognizer on the test recordings
    cargo test --release -p listen --lib audio::cue -- --ignored
                                                                # the stop sound, heard past the stop, types nothing
    cargo test --release -p listen --test tail -- --ignored     # a word said as the key comes up early is heard whole
    cargo test --release -p listen --test pauses -- --ignored   # the word after a long pause is heard
    cargo test --release -p voice --test daemon -- --ignored    # voice end to end, with speech's models
    cargo test --release -p voice --test listen -- --ignored    # dictation end to end, through voice's socket
    cargo run --release -p say --example pocket_bench -- --only en,de
                                                                # what Pocket costs on a Mac
    cargo run --release -p listen --example sweep -- crates/listen/tests/fixtures
                                                                # dictation's windows on recordings
    cargo run -p say --example agent_hosts -- <pid>...          # the apps hosting those agents
    scripts/make-fixtures.sh                                    # remake dictation's test recordings (macOS)
    scripts/check-windows.sh                                    # type-checks the Windows code on a Mac
    scripts/check-linux.sh                                      # builds and tests in a Lima VM
    scripts/check-menubar.sh                                    # builds the menu bar and tests its logic

A language's round trip speaks its test sentences through Pocket and
hears them back through dictation's Parakeet TDT v3, as speech plays
them, and fails if more words are misheard than it last measured on that
engine. It reads the models from voice's cache and fetches nothing:
`voice models --fetch` gets English's pack and dictation's model for the
language set, `scripts/fetch-models.sh` both of dictation's models, and
another language's pack lands there the first time voice speaks it.

Pocket's own checks read the packs from the same cache: English's once
fetched, another language's once voice has spoken it. The level check,
`the_reference_audio_matches_by_level`, also needs Kyutai's own clips in
`target/pocket-parakeet/reference/`, which `scripts/pocket-reference.sh`
makes.

The clone's check, and the encoder's among Pocket's, read Mimi's
encoder from the cache, where a `voice clone` puts it, and the prompts
in `target/emma-clone/`, 10 s of speech with Kyutai's own state of it
and 20 s with its latents. Neither has a token to fetch with.

[AGENTS.md](AGENTS.md) covers how to change voice.
