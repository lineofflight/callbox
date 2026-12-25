# Working on woofer

woofer is a Rust workspace, GPLv3-licensed, macOS first, that builds one binary, `woofer`, with 2 parts: `say`, an MCP server coding agents speak through in Kyutai's Pocket TTS, and `listen`, a key that types what you say, heard by NVIDIA's Parakeet (Parakeet Ultra on a Mac; Parakeet Unified for English or Parakeet TDT v3 for any language elsewhere). Models run on Core ML on a Mac and ONNX Runtime elsewhere. Both parts run in one daemon, `woofer run`, which launchd runs as one job; the commands reach it over its socket or say's port. On a Mac it ships as Woofer.app, whose executable is the Swift menu bar in `macos/menubar/`, with the binary beside it. The README says what it does; this file is how to change it.

## Before you finish

- Rust 2024. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`, all clean.
- Write the failing test first, see it fail, then make it pass.
- A change under `macos/menubar/` also passes `scripts/check-menubar.sh` (a plain `swift test` under the Command Line Tools loses the testing plugins). The app is checked by a run from a build directory, never by UI automation.
- Windows code: tables and decisions compile under `cfg(any(windows, test))`, so the Mac tests them; only the shell that calls Windows is `cfg(windows)`. `scripts/check-windows.sh` type-checks it on a Mac.
- Linux code is checked in the Lima VM `woofer` with `scripts/check-linux.sh`.
- Tests that need models or hardware are `#[ignore]`d. Run them one target at a time, never as a bare `cargo test -- --ignored`, for example `cargo test --release -p say --test english -- --ignored`, `cargo test --release -p listen --test ultra -- --ignored` or `cargo test --release -p woofer --test daemon -- --ignored`. The tests fetch nothing: `woofer models speech --fetch` and `woofer models dictation --fetch` get the defaults, `scripts/fetch-models.sh` every Parakeet, `scripts/smart-turn.sh` Smart Turn, which `--test turn` needs, `scripts/turn-eval-data.sh` the 2 GB of labelled clips `--test turn_eval` needs too, and `scripts/pocket-reference.sh` Kyutai's reference clips. The ignored tests in `audio::playback` (say) and `audio::speakers` (listen) play sound or turn the volume down: run them only when the user asks.
- Each language's round trip (`crates/say/tests/<language>.rs`) is held per engine to the error rate it last measured. Never loosen one to make it pass.

## Never

- Contact port 9663, the user's live woofer. Tests point `HOME` at a temporary directory (on Windows also `USERPROFILE` and `LOCALAPPDATA`), remove the `XDG_*` variables, as `crates/woofer/tests/cli.rs`'s `XDG` list does, and point `WOOFER_PORT` at a free port; a server a test starts binds port 0.
- Read or write the user's config, data, cache, models or logs in a test. The ignored model tests alone read the models, and never write there.
- Log or print what was said, typed or spoken: log that a dictation started or stopped and how long it took, or that an agent spoke, never the words.
- Start or stop the user's woofer, turn dictation on or off in it, load anything into launchd, run `scripts/install.sh`, run `woofer config` interactively, play sound, type into apps, turn the volume down, or run the eval scripts, unless the user asks.
- Prompt for a grant. A test gives the daemon `listen::grants::Fake`, and never runs `woofer start` or `woofer dictation on`, which register a real launchd job and fetch a model.
- Run the menu bar from an Applications folder, or install it, unless the user asks: from there it adds itself to the login items. Run it from a build directory (`scripts/bundle.sh <dir>`, then `<dir>/Woofer.app/Contents/MacOS/WooferMenuBar`); `--settings`, `--agents`, `--you` and `--about` open the window on a tab, `--hud-preview "some words"` shows the dictation window, `--icon PATH` writes every state of the menu bar icon to a PNG, and `--icon-demo` shows the icon with a menu that picks its state.
- Run a program from woofer without checking its signature, as `focus::signed` does for Herdr's and Rex's: what woofer runs gets its grants.
- Run `woofer clone` against the real microphone, or print or log the user's Hugging Face token. A test gives a clone a WAV file or a fake daemon's samples, and no token.
- Add a GPL, LGPL or AGPL dependency, or link one, unless the user agrees. Measuring against one locally is fine. Agreed so far: the system's libasound on Linux.
- Add a dependency without a reason the change can't do without.

## Style

- Match the code around you: short doc comments on public items that say why, and terse names.
- Write the name as woofer, lower case, except in the menu bar app, which writes Woofer. The parts are say and listen in the code; users see them as speech and dictation. "A dictation" is one spoken stretch.
- CHANGELOG.md keeps one entry, "First release.", under Unreleased until 0.1.0 ships.
- Public docs are casual but neutral, in short paragraphs, with real commands and output, digits for numbers, American spelling, no em dashes and no hype.
- Markdown isn't hard-wrapped: one line per paragraph or list item; editors wrap it.

## Where things are

- `crates/common/`: what both parts share: paths, the socket (`ipc.rs`), the port, the level and words feeds, the vocabulary format, project entries, resampling, download checks, and the Core ML and ONNX Runtime bits both models need.
- `crates/say/`: speech. `src/mcp.rs` is the MCP server, the `say` tool and its instructions, and the HTTP endpoints (`/health`, `/level`, `/words`); `src/speech.rs` the queue; `src/tts/pocket/` Pocket TTS, with `packs.rs` the table of each language's pack; `src/tts/pocket/mimi/` and `src/clone.rs` voice cloning; `src/voices.rs` the voices; `src/settings.rs` every user setting, declared once; `src/mute.rs` mutes and quiet hours; `src/agents/` the connected agents; `src/store.rs` the stats.
- `crates/listen/`: dictation. `src/session.rs` is a dictation from key to typed text; `src/live.rs` live mode, the microphone kept open and each turn sent; `src/turn.rs` and `src/smart_turn.rs` when a tapped dictation or a turn has ended; `src/engine/` the recognisers; `src/fix.rs` the reread and joins; `src/keys/` and `src/output/` the key and typing per system; `src/audio/` the microphone, sounds and volume; `src/grants.rs` the macOS grants; `src/notice.rs` why a dictation typed nothing; `src/secure.rs` secure input, which stops the key; `src/focus.rs` the folder of the app in front, for a project's vocabulary; `src/terminal.rs` the words sent straight to Rex and, in live mode, Herdr; `src/learn.rs` the vocabulary learned from a project's docs, by the menu bar's `--extract-vocab` on a Mac; `src/builtin.rs` the names it knows unasked.
- `crates/woofer/`: the binary. `src/main.rs` the command line; `src/daemon/` `woofer run`; `src/service/` `start`, `stop` and `dictation` per system; `src/tui/` `woofer config`; `src/settings.rs` `config get` and `set` and the JSON the menu bar reads; `src/herdr.rs` `woofer herdr`, which writes the Herdr mod built into the binary.
- `macos/`: the bundle's Info.plist, entitlements and icon. `macos/menubar/` is the menu bar, a Swift package: `Sources/WooferMenuBarKit/` holds the logic, no AppKit, and is what `swift test` checks; `Sources/WooferMenuBar/` is the app, which alone links Sparkle; `Updater.swift` runs it, only from an Applications folder and with `SUPublicEDKey` set. The app runs the `woofer` beside it and reads only its JSON, plus `/words` for the dictation window and `/level` for the icon. Under the Command Line Tools `@State` and `@FocusState` don't build, so window state lives in `SettingsModel`.
- `scripts/`: building, installing and releasing (`bundle.sh`, `install.sh`, `uninstall.sh`, `release.sh`, and `.ps1` ones for Windows), checks, model fetching and pinning.
- `integrations/`: the Antigravity plugin (`agy/`) and the Herdr mod (`herdr/woofer/`, checked with `herdr-app check`), which `woofer herdr install` writes into Herdr.
- `evals/cases/`: how well an agent follows the speak instructions.
- `docs/`: building on Linux and Windows.

## Evals

`scripts/eval.sh` runs `evals/cases/` through `claude plugin eval`: fresh Claude Code sessions with a throwaway plugin named woofer, talking to a silent `woofer run speech --serve-only --speak-log` on a free port. Each grader is one rule of the instructions.

- Run it after changing the instructions in `crates/say/src/mcp.rs` or `say`'s description, and before a release, and compare with the last run. Only when the user asks: runs are real Claude Code sessions.
- Results land in `target/evals/<timestamp>/report.html`, with every `say` in `speak.jsonl` beside it.
- A failing grader is a finding about the prompt. Fix the prompt, never the grader, unless the grader is wrong.

## Releasing

`scripts/release.sh <version>` checks the code, builds, signs and notarizes `Woofer.app`, zips it for a GitHub release and renders the Homebrew cask for lineofflight/homebrew-tap. It also renders `dist/appcast.xml`, which each GitHub release carries and installed apps read from the latest one, so never mark a release without one as latest. It refuses unless it runs on Apple Silicon, the tree is clean, Cargo.toml and `macos/Info.plist` are at `<version>`, CHANGELOG.md has a `## <version>` heading, and `cargo-about` is installed.

- `--dry-run`: signs with whatever identity it finds, skips notarizing, and touches nothing outside `dist/` and `target/`.
- No flag: needs a Developer ID Application identity (`WOOFER_SIGN_IDENTITY`, else the first) and the `notarytool` keychain profile `lineofflight` (`WOOFER_NOTARY_PROFILE`), or an App Store Connect key in `NOTARY_KEY`, `NOTARY_KEY_ID` and `NOTARY_ISSUER`.
- Every mode but `--dry-run` also needs the EdDSA key updates are signed with: the private half in the login keychain or `SPARKLE_EDDSA_KEY`, the public one as `SUPublicEDKey` in `macos/Info.plist`. It is made once, by a human, with `macos/menubar/.build/artifacts/sparkle/Sparkle/bin/generate_keys` (after `swift build` in `macos/menubar/`), which keeps the private half in the keychain and prints the public one to paste. Back it up with `generate_keys -x <file>`, kept out of the repository. While `SUPublicEDKey` is empty, the app looks for no updates.
- `--no-wait`: submits to Apple and prints how to finish.
- `--publish`: also tags, pushes and runs `gh release create`. A human runs this by hand.

## Network

On Linux and Windows the `ort` crate's build downloads ONNX Runtime from `cdn.pyke.io` and stalls with no error when that is blocked; `docs/linux.md` says how to fetch it by hand. A Mac builds no ONNX Runtime.
