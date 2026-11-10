# voice for Antigravity (agy)

One plugin does it all: it registers voice's MCP server and carries the one
rule agy needs to see the server's instructions.

- `mcp_config.json`: the server, named `voice`, at
  `http://127.0.0.1:8642/mcp`. agy names a plugin's server
  `<plugin>_<server>`, so it shows as `voice_voice`, with the tool
  `voice_voice/say`.
- `rules/AGENTS.md`: a one-line rule telling the model to read that
  server's instructions before its first reply. agy writes MCP server
  instructions to a file rather than into the prompt, so without the rule
  the model may never see them. The instructions themselves stay in voice.

## Install

Start voice first (see the [main README](../../README.md)). Then, from a
voice checkout:

```sh
agy plugin install ./integrations/agy
agy plugin enable voice
```

agy copies the plugin into `~/.gemini/config/plugins/voice/`, so reinstall
after changing it. Restart agy to pick it up.

The rule can be project-scoped instead: place this plugin's contents under
`.agents/plugins/voice` in a repository and agy loads it there without
`plugin install` or `enable`.

## Test

```sh
agy plugin validate integrations/agy
```
