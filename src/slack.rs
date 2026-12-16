use crate::state::{AppState, ChatMessage};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub async fn run_socket_mode(state: Arc<AppState>) {
    let app_token = match &state.slack_app_token {
        Some(t) => t.clone(),
        None => return,
    };

    loop {
        println!("[socket-mode] Opening connection to Slack...");
        let open_resp = state
            .http
            .post("https://slack.com/api/apps.connections.open")
            .bearer_auth(&app_token)
            .send()
            .await;

        let ws_url = match open_resp {
            Ok(r) => match r.json::<Value>().await {
                Ok(v) if v.get("ok").and_then(|b| b.as_bool()) == Some(true) => {
                    match v.get("url").and_then(|u| u.as_str()) {
                        Some(u) => u.to_string(),
                        None => {
                            eprintln!("[socket-mode] Missing url in response: {v}");
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            continue;
                        }
                    }
                }
                Ok(v) => {
                    eprintln!("[socket-mode] apps.connections.open failed: {v}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                Err(e) => {
                    eprintln!("[socket-mode] Failed to parse open response: {e}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            },
            Err(e) => {
                eprintln!("[socket-mode] HTTP error opening socket: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };

        match connect_async(&ws_url).await {
            Ok((ws_stream, _)) => {
                println!("[socket-mode] Connected to Slack! Listening for thread replies...");
                let (mut write, mut read) = ws_stream.split();

                while let Some(msg_res) = read.next().await {
                    match msg_res {
                        Ok(Message::Ping(data)) => {
                            let _ = write.send(Message::Pong(data)).await;
                        }
                        Ok(Message::Text(text)) => {
                            if let Ok(envelope) = serde_json::from_str::<Value>(&text) {
                                // Always ACK immediately so Slack does not retry
                                if let Some(eid) =
                                    envelope.get("envelope_id").and_then(|v| v.as_str())
                                {
                                    let ack = json!({ "envelope_id": eid }).to_string();
                                    let _ = write.send(Message::Text(ack.into())).await;
                                }

                                let msg_type = envelope
                                    .get("type")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                match msg_type {
                                    "hello" => {
                                        println!("[socket-mode] Handshake complete (hello)");
                                    }
                                    "disconnect" => {
                                        println!("[socket-mode] Slack requested reconnect...");
                                        break;
                                    }
                                    "events_api" => {
                                        if let Some(payload) = envelope.get("payload") {
                                            process_slack_event(&state, payload).await;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Ok(Message::Close(_)) => {
                            println!("[socket-mode] Connection closed by Slack, reconnecting...");
                            break;
                        }
                        Err(e) => {
                            eprintln!("[socket-mode] Read error: {e}");
                            break;
                        }
                        _ => {}
                    }
                }
            }
            Err(e) => {
                eprintln!("[socket-mode] WebSocket connect error: {e}");
            }
        }

        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

/// Shared handler for both Socket Mode events and HTTP `/slack/events` webhooks.
pub async fn process_slack_event(state: &Arc<AppState>, payload: &Value) {
    let Some(event) = payload.get("event") else {
        return;
    };

    // Ignore bot messages and message subtypes (edits, deletes, joins, etc.)
    if event.get("bot_id").is_some() || event.get("subtype").is_some() {
        return;
    }

    // Optional channel check when running in live Slack mode
    if let (Some(expected_ch), Some(ev_ch)) = (
        state.channel_id.as_deref(),
        event.get("channel").and_then(|v| v.as_str()),
    ) {
        if ev_ch != expected_ch {
            return;
        }
    }

    let thread_ts = event.get("thread_ts").and_then(|v| v.as_str());
    let msg_ts = event.get("ts").and_then(|v| v.as_str());
    let text = event.get("text").and_then(|v| v.as_str());

    // Must be a reply inside a thread (not a top-level message)
    let (Some(ts), Some(text)) = (thread_ts, text) else {
        return;
    };
    if msg_ts == Some(ts) {
        return;
    }

    let Some(session_id) = state.thread_to_session.read().await.get(ts).cloned() else {
        return;
    };

    let sender = if let Some(name) = event.get("user_name").and_then(|v| v.as_str()) {
        name.to_string()
    } else if let Some(uid) = event.get("user").and_then(|v| v.as_str()) {
        state.resolve_slack_user_name(uid).await
    } else {
        "Support (Slack)".to_string()
    };

    let reply = ChatMessage {
        sender,
        text: text.to_string(),
        ts: msg_ts
            .map(|s| s.to_string())
            .unwrap_or_else(|| state.next_ts()),
        from_slack: true,
    };

    state
        .history
        .write()
        .await
        .entry(session_id.clone())
        .or_default()
        .push(reply.clone());

    if let Some(tx) = state.channels.read().await.get(&session_id) {
        if let Ok(json_str) = serde_json::to_string(&reply) {
            let _ = tx.send(json_str);
        }
    }

    state.broadcast_sim_snapshot().await;
}
