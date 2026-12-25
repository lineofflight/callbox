# woofer for Antigravity (agy)

There are two pieces: woofer's MCP server, which you register on its own, and a rules-only plugin that makes sure agy reads the server's instructions.

- The server, at `http://127.0.0.1:9663/mcp`. Registered on its own, agy names it `woofer`, with the tool `woofer/say`. If a plugin registered it, agy would call it `woofer_woofer`.
- `rules/AGENTS.md`: a one-line rule telling the model to read that server's instructions before its first reply. agy writes MCP server instructions to a file rather than into the prompt, so without the rule the model may never see them. The instructions themselves stay in woofer.

## Install

Start woofer first (see the [main README](../../README.md)). Then, from a woofer checkout:

```sh
agy mcp add woofer http://127.0.0.1:9663/mcp
agy plugin install ./integrations/agy
agy plugin enable woofer
```

agy copies the plugin into `~/.gemini/config/plugins/woofer/`, so reinstall after changing it. Restart agy to pick it up.

If you installed an earlier version of the plugin, which registered the server itself, run `agy plugin uninstall woofer` first.

The rule can be project-scoped instead: place this plugin's contents under `.agents/plugins/woofer` in a repository and agy loads it there without `plugin install` or `enable`. You still need `agy mcp add`.

If you copy the plugin from a Mac to another machine with tar or scp, leave out the macOS AppleDouble `._*` files, for example with `COPYFILE_DISABLE=1 tar ...`. A stray `rules/._AGENTS.md` breaks `agy plugin validate`.

## Test

```sh
agy plugin validate integrations/agy
```
