# Slack Web Chat Demo (Rust + Axum + SSE + Socket Mode)

Two-way chat between a website and Slack threads. Uses **Slack Socket Mode**, so anyone with this repo and `.env` can run it locally on Mac, Windows, or Linux with **no ngrok, no public URL, and no firewall setup**.

## Screenshots

### Website Visitor Chat (`/?user=Alice`)
![Website Visitor Chat](docs/web-chat.png)

### Local Slack Thread Simulator (`/slack`)
![Slack Thread Simulator](docs/slack-simulator.png)

## Project Structure

```text
slack-web-chat-demo/
├── skills/slack-setup/SKILL.md   # Step-by-step Slack App setup & troubleshooting guide
├── src/
│   ├── main.rs                   # Thin entrypoint (loads .env, starts Socket Mode + HTTP)
│   ├── lib.rs                    # Library exports for integration tests
│   ├── state.rs                  # Shared AppState, session/thread maps, env helpers
│   ├── slack.rs                  # Slack Socket Mode WebSocket loop & event filtering
│   └── routes.rs                 # Axum routes (/send, /events, /history, /health, UI)
├── ui/
│   ├── index.html                # Website visitor chat page
│   ├── styles.css                # Chat UI stylesheet
│   ├── app.js                    # Browser SSE + POST /send client
│   └── slack-sim.html            # Built-in local Slack thread simulator (/slack)
├── tests/integration.rs          # Automated checks & assertions
├── .env.example                  # Template for Slack credentials
└── Cargo.toml
```

## Quick Start

1. **Configure Slack credentials** (see `skills/slack-setup/SKILL.md` for the full Slack App setup walkthrough):
   ```bash
   cp .env.example .env
   ```
   Fill in `SLACK_BOT_TOKEN` (`xoxb-...`), `SLACK_APP_TOKEN` (`xapp-...`), and `SLACK_CHANNEL_ID` (`C...`).
   *(Leave them blank to run in local Demo Simulator mode.)*

2. **Run verification tests:**
   ```bash
   cargo test
   ```

3. **Start the server:**
   ```bash
   cargo run
   ```

4. **Open in browser:**
   - Visitor chat: `http://127.0.0.1:3199/?user=Alice` (open `?user=Bob` in another tab for a separate thread)
   - Health check: `http://127.0.0.1:3199/health`
   - Local Slack simulator (demo mode): `http://127.0.0.1:3199/slack`

## What the Tests Verify (`cargo test`)

- `/health` mode detection (Demo vs Live Slack Socket Mode)
- First visitor message creates a thread; follow-ups stay inside the same `thread_ts`
- Multiple visitors get isolated threads
- Slack `url_verification` challenge handling
- Multiple Slack thread replies stream to the visitor in order via SSE and persist in `/history/{session_id}`
- Echo-loop prevention (`bot_id` ignored), subtype filtering, top-level chatter ignored, and channel isolation
- UI pages and static assets (`/`, `/slack`, `/static/styles.css`, `/static/app.js`) serve cleanly

## Session & Thread Persistence

Current behavior (in-memory prototype):

- **Refreshing the same tab:** Keeps the thread (the session ID is stored in `sessionStorage` and history reloads from `/history/{session_id}`).
- **Closing the tab and reopening:** Starts a new Slack thread because `sessionStorage` is cleared when the tab closes.
- **Reopening a specific thread via URL:** Supported by passing `?session=<id>` in the URL (for example `/?user=Alice&session=alice-123`) as long as the server has not restarted.
- **Server restart:** Thread mappings (`session_id <-> thread_ts`) and message history are currently stored in memory only, so restarting the server resets them.

To make threads persist across closing the browser and server restarts:

1. **Browser:** Switch `sessionStorage` to `localStorage` (and/or write `?session=...` into the URL bar so threads are bookmarkable).
2. **Server:** Persist `session_id <-> thread_ts` and message history in SQLite (or DynamoDB), or fetch prior thread messages from Slack via `conversations.replies`.

## Hosting on AWS

- **Fastest path (minimal changes):** Run the compiled Rust binary on a small **EC2 `t4g.micro`** (or **AWS App Runner**) behind HTTPS, plus SQLite or DynamoDB to persist `session_id <-> thread_ts` across restarts.
- **Serverless path:** Replace Socket Mode with HTTP Events API (`/slack/events` + `X-Slack-Signature` check), replace SSE with **API Gateway WebSocket API** (or polling), and store state in **DynamoDB**.
