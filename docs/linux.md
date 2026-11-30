# callbox on Linux

callbox builds and runs on Linux, though it ships for the Mac only. `scripts/check-linux.sh` builds and tests it in an Ubuntu VM.

## Build

You need Rust and, on Ubuntu:

    sudo apt-get install build-essential pkg-config libasound2-dev libssl-dev libxkbcommon-dev
    cargo build --release

### If the build stalls

The `ort` crate's build script downloads ONNX Runtime from `cdn.pyke.io` on first build. An outbound firewall must allow that host, or the build stalls with no error. If you can't allow it, fetch the archive by hand:

1. Find the row for your target and feature set in `~/.cargo/registry/src/.../ort-sys-<version>/build/download/dist.tsv`.
2. Download it with `curl -4 -sSL -o ort.tar.lzma2 <url>`.
3. Check `sha256sum ort.tar.lzma2` against that row's hash.
4. Create `dfbin/<target>/<hash>/` in ort's cache, `~/.cache/ort.pyke.io` on Linux or `%LOCALAPPDATA%\ort.pyke.io` on Windows, and extract into it with `xz -dc --format=raw --lzma2=dict=64MiB ort.tar.lzma2 | tar -x -C <that directory>`.

The archive is a tar stream, so decompressing alone leaves a blob instead of the files ort-sys expects.

## Run

Nothing starts callbox at login on Linux, so run it from your compositor's session, where Wayland's variables are, as `exec callbox run` in sway's config. `callbox stop` stops that running callbox, and `callbox dictation on` turns dictation on in it. With none running, `callbox start` says how to start it.

Pocket TTS and Parakeet run on the CPU through ONNX Runtime. Speech's English pack is about 170 MB here.

## Dictation

Dictation hears English by default, through Parakeet Unified, about 660 MB. With `language = "any"` under `[dictation]` it hears 25 European languages through Parakeet TDT v3, about 670 MB, a little less accurately in English. Only the model the setting needs is fetched.

`background.volume` does nothing here yet: other sound plays on while you dictate.

## The key

Wayland lets no app see global keys, so bind one in your compositor to `callbox key`, which reaches callbox over its socket:

    callbox key press|release|toggle|cancel

`toggle` starts a dictation or stops the one running, and `cancel` cancels one, as Esc does. In sway:

    exec callbox run
    bindsym --no-repeat F9 exec callbox key press
    bindsym --release F9 exec callbox key release

callbox types through the compositor's virtual keyboard (sway, Hyprland), or through X11. Wayland doesn't say which app is in front, so a dictation is typed into whichever is when you stop.

In Hyprland the release needs the flags `rtin`, so it fires even when Super comes up first and a plain d still gets through:

    exec-once = callbox run
    bind = SUPER, D, exec, callbox key press
    bindrtin = SUPER, D, exec, callbox key release

Or in Omarchy's `~/.config/hypr/bindings.lua`:

    o.bind_hold("SUPER + D", "Start dictation", "callbox key press", "Stop dictation", "callbox key release")

While it types, callbox has Hyprland match no bind against its own keyboard, so a Super still held doesn't turn your words into shortcuts. If the log says Hyprland didn't, add this to `hyprland.conf`:

    device {
        name = hl-virtual-keyboard-callbox
        keybinds = false
    }

## Files

| What | Where |
| --- | --- |
| `config.toml`, `vocabulary.txt` | `$XDG_CONFIG_HOME/callbox` |
| History, stats, your own voices | `$XDG_DATA_HOME/callbox` |
| Models | `$XDG_CACHE_HOME/callbox` |
| Logs | `$XDG_CACHE_HOME/callbox/logs` |

The XDG directories fall back to `~/.config`, `~/.local/share` and `~/.cache`. callbox's socket is `$XDG_RUNTIME_DIR/callbox.sock`.
