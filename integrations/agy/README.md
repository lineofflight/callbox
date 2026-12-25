# woofer for Antigravity (agy)

One plugin does it all: it registers woofer's MCP server and carries the one
rule agy needs to see the server's instructions.

- `mcp_config.json`: the server, named `woofer`, at
  `http://127.0.0.1:9663/mcp`. agy names a plugin's server
  `<plugin>_<server>`, so it shows as `woofer_woofer`, with the tool
  `woofer_woofer/say`.
- `rules/AGENTS.md`: a one-line rule telling the model to read that
  server's instructions before its first reply. agy writes MCP server
  instructions to a file rather than into the prompt, so without the rule
  the model may never see them. The instructions themselves stay in woofer.

## Install

Start woofer first (see the [main README](../../README.md)). Then, from a
woofer checkout:

```sh
agy plugin install ./integrations/agy
agy plugin enable woofer
```

agy copies the plugin into `~/.gemini/config/plugins/woofer/`, so reinstall
after changing it. Restart agy to pick it up.

The rule can be project-scoped instead: place this plugin's contents under
`.agents/plugins/woofer` in a repository and agy loads it there without
`plugin install` or `enable`.

## Test

```sh
agy plugin validate integrations/agy
```
