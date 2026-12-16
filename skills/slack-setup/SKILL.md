---
name: slack-web-chat-setup
description: "Guide Slack App setup, .env config, verification, and deployment for slack-web-chat-demo."
version: 1.0.0
---

# Slack Web Chat Setup Guide

Follow this checklist to connect a real Slack workspace to `slack-web-chat-demo` (portable Socket Mode — works on any laptop with no ngrok or public URL).

## 1. Create the Slack App

1. Open **https://api.slack.com/apps** → **Create New App** → **From scratch**.
2. Name it (e.g., `Website Support Chat`) and choose your workspace.

## 2. Enable Socket Mode (`SLACK_APP_TOKEN`)

1. Left sidebar → **Socket Mode** → toggle **Enable Socket Mode** ON.
2. Generate an App-Level Token with scope `connections:write`.
3. Copy the **`xapp-...`** token → set as `SLACK_APP_TOKEN` in `.env`.

## 3. Add Bot Scopes (`SLACK_BOT_TOKEN`)

1. Left sidebar → **OAuth & Permissions** → **Bot Token Scopes**:
   - `chat:write` — post website visitor messages into Slack
   - `channels:history` — read thread replies in public channels
   - `groups:history` — read thread replies in private channels (optional)
   - `users:read` — display real Slack names instead of user IDs (optional)
2. Click **Install to Workspace** and copy the **Bot User OAuth Token** (`xoxb-...`) → set as `SLACK_BOT_TOKEN` in `.env`.
   - Do **not** use a User OAuth Token (`xoxp-...`).

## 4. Subscribe to Bot Events

1. Left sidebar → **Event Subscriptions** → **Subscribe to bot events** (leave Workspace events at `0`):
   - `message.channels` (public channels)
   - `message.groups` (private channels, optional)
2. Save changes.

## 5. Invite Bot & Get Channel ID (`SLACK_CHANNEL_ID`)

1. In Slack, open your target channel and run `/invite @YourBotName`.
2. Click the channel name at the top → scroll to the bottom → copy the **Channel ID** (`C...`) → set as `SLACK_CHANNEL_ID` in `.env`.

## 6. Configure `.env` & Verify

```bash
cp .env.example .env
# Paste SLACK_BOT_TOKEN, SLACK_APP_TOKEN, SLACK_CHANNEL_ID
cargo test
cargo run
```

Verify the running server:

```bash
curl -sf http://127.0.0.1:3199/health
```

Expected response in live mode:
```json
{"ok":true,"live_slack":true,"socket_mode":true,"channel_id":"C..."}
```

And server logs should print:
`[socket-mode] Handshake complete (hello)`

## 7. Quick Smoke Test

1. Open `http://127.0.0.1:3199/?user=Alice` and send a message.
2. Confirm the message appears in your Slack channel.
3. Reply **inside that Slack thread** → confirm the reply appears live in the browser.
4. Send a follow-up from Alice → confirm it posts inside the same Slack thread.

## Troubleshooting

- **Port conflict:** Do not rely on global `PORT` (often `5432` for Postgres). Set `APP_PORT=3199` in `.env`.
- **`not_in_channel` error:** Run `/invite @YourBotName` in the target Slack channel.
- **Replies not arriving on web:** Confirm you replied *inside the thread* (top-level channel messages are ignored) and `message.channels` / `message.groups` is enabled under Bot Events.
