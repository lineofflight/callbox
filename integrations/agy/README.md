# PSST for Antigravity (agy)

One plugin does it all: it registers PSST's MCP server and carries the one
rule agy needs to see the server's instructions.

- `mcp_config.json`: PSST's server, at `http://127.0.0.1:7778/mcp`. agy
  names a plugin's server `<plugin>_<server>`, so it shows as
  `psst_mcp`, with the tool `psst_mcp/say`.
- `rules/AGENTS.md`: a one-line rule telling the model to read that
  server's instructions before its first reply. agy writes MCP server
  instructions to a file rather than into the prompt, so without the rule
  the model may never see them. The instructions themselves stay in PSST.

## Install

Start PSST first (see the [main README](../../README.md)). Then, from a
PSST checkout:

```sh
agy plugin install ./integrations/agy
agy plugin enable psst
```

Or install the plugin straight from GitHub:

```sh
agy plugin install https://github.com/lineofflight/psst/tree/main/integrations/agy
agy plugin enable psst
```

agy copies the plugin into `~/.gemini/config/plugins/psst/`, so reinstall
after changing it. Restart agy to pick it up.

The rule can be project-scoped instead: place this plugin's contents under
`.agents/plugins/psst` in a repository and agy loads it there without
`plugin install` or `enable`.

## Test

```sh
agy plugin validate integrations/agy
```
