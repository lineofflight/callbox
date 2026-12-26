# woofer

Voice in, voice out, for your agents.

Your agents tell you out loud what they're doing: a few words when they start on something, and a sentence or two when they're wrapping up. The longer reply stays on screen, in full.

Kyutai's Pocket TTS speaks and NVIDIA's Parakeet hears, both on your own machine. Nothing you or your agents say leaves it.

## Install

woofer needs a Mac with Apple Silicon and macOS 14 (Sonoma) or later. It also builds on [Linux](docs/linux.md) and [Windows](docs/windows.md), though it doesn't ship for them.

With Homebrew:

    brew install --cask lineofflight/tap/woofer
    open -a Woofer

Opening Woofer starts it and puts it in the menu bar, with your last dictations and settings.

Or build from a clone of the repository (needs Rust 1.92+ and Xcode command line tools):

    scripts/install.sh

The first start downloads the speech model, about 370 MB.

Dictation stays off until you turn it on, in Settings on the You tab or with:

    woofer dictation on

The first time, that downloads Parakeet (about 630 MB). Both then walk you through macOS Microphone and Accessibility permissions.

Woofer checks for a new version once a day and asks before it installs one. Check for Updates… in the menu does it right away, and Settings > General turns the daily check off.

## Connect your agents

woofer serves an MCP server at `http://127.0.0.1:9663/mcp` with one tool, `say`.

    claude mcp add -s user --transport http woofer http://127.0.0.1:9663/mcp

Any other MCP client that speaks streamable HTTP can connect to the same URL (`woofer prompt` prints the agent instructions). Antigravity also needs a small plugin, in [integrations/agy](integrations/agy/README.md).

For agents running over SSH, forward port 9663.

## Using it

Hold Right Command while you speak and let go when you're done, or tap it and speak: it stops a second after you finish a thought, or when you tap again. Your words are typed into whatever has focus. On a Mac, if another window has come to the front by then, as when an agent's script switches apps, yours is brought back just long enough to type them. When nothing gets typed, because that window is gone, a password field has the keyboard or the microphone sent only silence, the dictation window says why for a few seconds, and the words wait in the menu. While an app keeps secure input on, as Secure Keyboard Entry in Terminal or iTerm2 does, macOS hides your keys from woofer and lets it type nothing, so the key starts no dictation, and the window and `woofer status` name the app.

- Esc cancels.
- Pressed with another key, as in ⌘C, it's a normal shortcut.
- Double-tap it, or flip Live Mode in the menu bar or run `woofer live`, to keep the mic open (two rising notes say it's on, two falling ones that it's off): each thing you say is typed into the window that was in front when live mode started and sent with Return there. On a Mac that window is brought back as above while you're in another one, and closing it ends live mode. A tap sends what you're saying now; holding the key pauses listening until you let go; a double tap, Esc, 5 minutes of silence or locking the screen ends it. On speakers you can talk over an agent to stop it, where the microphone has voice detection (macOS 14 and later); elsewhere it doesn't listen while an agent speaks.
- Agents pause while you dictate, and the Mac's other audio ducks automatically.
- To keep dictation to a few apps on a Mac, add them under Type into in Settings > You, or list them under `[dictation]` in `~/.config/woofer/config.toml`, as `apps = ["Herdr", "Zed"]`. Every dictation, held, tapped or live, then goes to the last of their windows you were in, brought to the front just long enough to type, and never anywhere else. With none of them open, the words wait in the menu. Rex takes every dictation, and Herdr each live turn as you finish it, without coming to the front.

Run `woofer --help` for the full command list.

A [Herdr](https://github.com/lineofflight/herdr) mod in [integrations/herdr/woofer](integrations/herdr/woofer) shows which agent is speaking, in a card at the window's bottom right, and a click on the card shows the agent. It comes with woofer: install it into Herdr, then open it once on each layout you use:

    woofer herdr install
    herdr-app do mod.open '{"name":"woofer"}'

Or open woofer from the command palette (Cmd+Shift+P). It comes back with that layout from then on. Run `woofer herdr install` again after upgrading woofer to update the mod, and `woofer herdr uninstall` to remove it.

## Voices

woofer comes with 21 voices, all Kyutai's. Pick one in Settings, in `woofer config`, or with:

    woofer config set speech.voice eve

`woofer clone me` makes one of your own from 10 seconds of you reading. It needs a Hugging Face account that has accepted [Kyutai's terms](https://huggingface.co/kyutai/pocket-tts), as the part of Pocket TTS that hears a voice is gated.

A voice that is already a Pocket TTS voice state needs no account. Give it a folder in `~/.local/share/woofer/voices`, with a state for each language it should speak, named after that language's model: `english_2026-10`, `french`, `german`, `spanish`, `portuguese`, `italian` or `dutch`. A state only fits the model it was made with. [lineofflight/pocket-tts-kokoro-voices](https://huggingface.co/lineofflight/pocket-tts-kokoro-voices) has them for 37 of Kokoro's voices. For Heart in English:

    mkdir -p ~/.local/share/woofer/voices/heart
    curl -fL -o ~/.local/share/woofer/voices/heart/english_2026-10.safetensors https://huggingface.co/lineofflight/pocket-tts-kokoro-voices/resolve/main/english_2026-10/af_heart.safetensors
    woofer config set speech.voice heart

In a language it has no state for, Charles speaks instead.

## Privacy

Everything runs locally on your Mac. Nothing you say or type, and nothing your agents say, leaves your machine or is written to a log. The only network traffic is downloading the models from Hugging Face once, and a daily check on GitHub for a new version, which you can turn off.

## Uninstall

    brew uninstall --zap --cask woofer

Or from a source checkout, `scripts/uninstall.sh`. `woofer stop` alone stops the daemon and removes it from login items; opening Woofer starts it again.

## Credits

The idea of agents speaking came from a conversation with [PerIPan](https://github.com/PerIPan).

Full model, voice, and library attributions live in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). woofer is licensed under GPLv3 ([LICENSE](LICENSE)).

## Development

    cargo test --workspace
    scripts/check-menubar.sh

See [AGENTS.md](AGENTS.md) for architecture and test notes.
