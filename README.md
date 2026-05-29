# token-watcher

A macOS menubar tray that shows your Claude and Codex usage at a glance.

Two rows in the menubar:

- **CLA** — Claude's 5-hour and weekly windows, pulled from Anthropic's
  `/api/oauth/usage` endpoint.
- **CDX** — Codex's 5-hour and weekly windows, pulled from
  `chatgpt.com/backend-api/wham/usage` (the same endpoint the Codex CLI's
  "Usage remaining" menu uses).

Click the tray for a popover with full percentages, bar fills, and reset
timers. Colors go green → orange → red as the windows fill.

The packaged bundle is named `Codex Menubar.app` for historical reasons.

## Run it

This project uses [`mise`](https://mise.jdx.dev/) for task running.

```bash
mise run dev       # cargo tauri dev — live-reload, foreground
mise run build     # produces src-tauri/target/release/bundle/macos/Codex Menubar.app
mise run install   # copies the built .app into /Applications/
```

You can also invoke Cargo directly:

```bash
cd src-tauri && cargo tauri dev
```

## Security

token-watcher reads two credentials from your local machine and makes two
HTTPS calls. Nothing else leaves the host.

- **Claude OAuth token.** Read via `security find-generic-password -s
  "Claude Code-credentials"` (the same keychain item Claude Code uses).
  Sent as `Authorization: Bearer …` to
  `https://api.anthropic.com/api/oauth/usage`.
- **Codex access token.** Read from `~/.codex/auth.json`
  (`tokens.access_token`, written by the Codex CLI). Sent as
  `Authorization: Bearer …` to
  `https://chatgpt.com/backend-api/wham/usage`.

Both tokens stay in memory only — never logged, never persisted, never
sent anywhere except the provider's own API. If either credential is
missing or expired, that provider's row just shows `—` (Codex
additionally falls back to reading the most recent rollout file in
`~/.codex/sessions/`).

If you don't trust this app with those credentials, don't install it.
The relevant code is in
[`src-tauri/src/claude.rs`](src-tauri/src/claude.rs) and
[`src-tauri/src/codex.rs`](src-tauri/src/codex.rs) — short enough to
read in a few minutes.

## Polling

- Codex: every 30 seconds.
- Claude: 5-minute steady cadence, nudged sooner when Claude Code writes
  to `~/.claude/projects/` (so the menubar refreshes within seconds of
  finishing a Claude turn). Exponential backoff on errors.
