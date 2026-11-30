# callbox on Windows

callbox builds for Windows 11, and its Windows code is type-checked from a Mac, but callbox itself has not yet run there. It ships for the Mac only.

## Install

You need Rust, Git and Visual Studio Build Tools 2022. Clone the repository and run the script in an ordinary terminal, not one run as administrator:

    powershell -ExecutionPolicy Bypass -File scripts\install.ps1

`-ExecutionPolicy Bypass` lets that one script run and changes no setting. If something is missing, the script names it and prints the `winget` command that installs it.

The script installs `callbox.exe`, and the `DirectML.dll` it loads, to `.local\bin` in your profile, and runs `callbox start`, which registers callbox with Task Scheduler, so it starts when you log on. It never edits your `PATH`: if that directory isn't on it, the script prints the line that adds it.

If the build stalls on ONNX Runtime, see [If the build stalls](linux.md#if-the-build-stalls); on Windows ort's cache is `%LOCALAPPDATA%\ort.pyke.io`.

To update, pull and run the script again; `--no-start` installs without starting. `scripts\uninstall.ps1` removes callbox and its task, and leaves your models, history, stats and config.

## What differs from the Mac

- If callbox crashes, it starts again within 10 seconds. A second `callbox.exe` in Task Manager is the one that watches for that.
- Run `callbox start`, `callbox stop` and the uninstall script from the same kind of terminal each time. A task made in one run as administrator can only be removed from one.
- An agent you reach over SSH into the PC is refused: it runs outside your desktop session.
- In `config.toml` a project's path goes in single quotes, or with `/`: `[projects.'C:\code\app']`. Save your files as UTF-8; Windows PowerShell's `>` writes UTF-16.
- Dictation hears English by default; `language = "any"` under `[dictation]` hears 25 European languages. `background.volume` does nothing yet.
- The key is watched by a keyboard hook, so it needs no binding. Right Command in the config is the right Windows key, Right Option is Right Alt, and `fn`, which Windows doesn't see, acts as Right Control.

## Files

| What | Where, in your profile |
| --- | --- |
| `config.toml`, `vocabulary.txt` | `.config\callbox` |
| History, stats, your own voices | `.local\share\callbox` |
| Models | `%LOCALAPPDATA%\callbox\cache` |
| Logs | `%LOCALAPPDATA%\callbox\logs` |
