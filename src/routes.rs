use crate::{
    slack::process_slack_event,
    state::{AppState, ChatMessage, SendMsg, SimThread},
};
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse,
    },
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{convert::Infallible, sync::Arc};
use tokio_stream::{wrappers::BroadcastStream, StreamExt};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const SLACK_SIM_HTML: &str = include_str!("../ui/slack-sim.html");
const STYLES_CSS: &str = include_str!("../ui/styles.css");
const APP_JS: &str = include_str!("../ui/app.js");

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index_page))
        .route("/slack", get(slack_sim_page))
        .route("/static/styles.css", get(styles_css))
        .route("/static/app.js", get(app_js))
        .route("/health", get(health))
        .route("/send", post(send_to_slack))
        .route("/history/{session_id}", get(get_history))
        .route("/events/{session_id}", get(sse_stream))
        .route("/slack/events", post(slack_webhook))
        .route("/slack-sim/threads", get(sim_threads))
        .route("/slack-sim/stream", get(sim_stream))
        .with_state(state)
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "live_slack": state.is_live_slack(),
        "socket_mode": state.is_socket_mode(),
        "channel_id": state.channel_id,
    }))
}

async fn get_history(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Json<Value> {
    let msgs = state
        .history
        .read()
        .await
        .get(&session_id)
        .cloned()
        .unwrap_or_default();
    let thread_ts = state
        .session_to_thread
        .read()
        .await
        .get(&session_id)
        .cloned();
    Json(json!({
        "thread_ts": thread_ts,
        "messages": msgs,
        "live_slack": state.is_live_slack(),
        "socket_mode": state.is_socket_mode(),
    }))
}

async fn send_to_slack(
    State(state): State<Arc<AppState>>,
    Json(msg): Json<SendMsg>,
) -> impl IntoResponse {
    let user_name = msg
        .user_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Visitor".to_string());

    state
        .session_users
        .write()
        .await
        .insert(msg.session_id.clone(), user_name.clone());

    let existing_ts = state
        .session_to_thread
        .read()
        .await
        .get(&msg.session_id)
        .cloned();

    let msg_ts: String;
    let thread_ts: String;

    if let (Some(token), Some(channel)) = (&state.slack_bot_token, &state.channel_id) {
        let mut body = json!({
            "channel": channel,
            "text": format!("*{user_name}*: {}", msg.text),
        });
        if let Some(ts) = &existing_ts {
            body["thread_ts"] = json!(ts);
        }

        let resp: Value = match state
            .http
            .post("https://slack.com/api/chat.postMessage")
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r.json().await.unwrap_or_default(),
            Err(e) => {
                eprintln!("[slack] chat.postMessage network error: {e}");
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"ok": false, "error": e.to_string()})),
                );
            }
        };

        if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            let err = resp
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown_slack_error");
            eprintln!("[slack] chat.postMessage error: {err} (full: {resp})");
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({"ok": false, "error": err})),
            );
        }

        msg_ts = resp
            .get("ts")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| state.next_ts());
        thread_ts = existing_ts.clone().unwrap_or_else(|| msg_ts.clone());
    } else {
        msg_ts = state.next_ts();
        thread_ts = existing_ts.clone().unwrap_or_else(|| msg_ts.clone());
    }

    if existing_ts.is_none() {
        state
            .session_to_thread
            .write()
            .await
            .insert(msg.session_id.clone(), thread_ts.clone());
        state
            .thread_to_session
            .write()
            .await
            .insert(thread_ts.clone(), msg.session_id.clone());
    }

    let chat_msg = ChatMessage {
        sender: user_name,
        text: msg.text,
        ts: msg_ts,
        from_slack: false,
    };

    state
        .history
        .write()
        .await
        .entry(msg.session_id.clone())
        .or_default()
        .push(chat_msg.clone());

    state.broadcast_sim_snapshot().await;

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "thread_ts": thread_ts,
            "message": chat_msg
        })),
    )
}

async fn slack_webhook(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    if payload.get("type").and_then(|v| v.as_str()) == Some("url_verification") {
        let challenge = payload
            .get("challenge")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        return (StatusCode::OK, Json(json!({ "challenge": challenge }))).into_response();
    }

    process_slack_event(&state, &payload).await;
    StatusCode::OK.into_response()
}

async fn sse_stream(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.subscribe_session(session_id).await;
    let stream = BroadcastStream::new(rx)
        .filter_map(|res| res.ok().map(|data| Ok(Event::default().data(data))));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn sim_threads(State(state): State<Arc<AppState>>) -> Json<Vec<SimThread>> {
    Json(state.get_sim_threads().await)
}

async fn sim_stream(
    State(state): State<Arc<AppState>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.slack_sim_tx.subscribe();
    let stream = BroadcastStream::new(rx)
        .filter_map(|res| res.ok().map(|data| Ok(Event::default().data(data))));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn index_page() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn slack_sim_page() -> Html<&'static str> {
    Html(SLACK_SIM_HTML)
}

async fn styles_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLES_CSS)
}

async fn app_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        APP_JS,
    )
}
