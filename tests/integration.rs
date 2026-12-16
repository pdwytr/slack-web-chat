use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use slack_web_chat_demo::{build_router, state::AppState};
use tower::ServiceExt;

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn post_json(uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn health_reports_demo_and_socket_modes() {
    let demo_app = build_router(AppState::demo());
    let res = demo_app
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["live_slack"], false);
    assert_eq!(body["socket_mode"], false);

    let live_state = AppState::new(
        Some("xoxb-test".into()),
        Some("xapp-test".into()),
        Some("C12345".into()),
    );
    let live_app = build_router(live_state);
    let res = live_app
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = json_body(res).await;
    assert_eq!(body["live_slack"], true);
    assert_eq!(body["socket_mode"], true);
    assert_eq!(body["channel_id"], "C12345");
}

#[tokio::test]
async fn send_creates_thread_and_reuses_thread_ts_on_followup() {
    let app = build_router(AppState::demo());

    let r1 = app
        .clone()
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "s1", "user_name": "Alice", "text": "Hello!" }),
        ))
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);
    let b1 = json_body(r1).await;
    let ts1 = b1["thread_ts"].as_str().unwrap().to_string();
    assert!(!ts1.is_empty());

    let r2 = app
        .clone()
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "s1", "user_name": "Alice", "text": "Follow-up" }),
        ))
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::OK);
    let b2 = json_body(r2).await;
    assert_eq!(b2["thread_ts"], ts1, "follow-up must stay in same thread");

    let hist_res = app
        .oneshot(
            Request::builder()
                .uri("/history/s1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let hist = json_body(hist_res).await;
    assert_eq!(hist["thread_ts"], ts1);
    assert_eq!(hist["messages"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn separate_users_get_isolated_threads() {
    let app = build_router(AppState::demo());

    let r1 = app
        .clone()
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "alice", "user_name": "Alice", "text": "Hi from Alice" }),
        ))
        .await
        .unwrap();
    let ts_alice = json_body(r1).await["thread_ts"].as_str().unwrap().to_string();

    let r2 = app
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "bob", "user_name": "Bob", "text": "Hi from Bob" }),
        ))
        .await
        .unwrap();
    let ts_bob = json_body(r2).await["thread_ts"].as_str().unwrap().to_string();

    assert_ne!(ts_alice, ts_bob);
}

#[tokio::test]
async fn slack_url_verification_echoes_challenge() {
    let app = build_router(AppState::demo());
    let res = app
        .oneshot(post_json(
            "/slack/events",
            json!({ "type": "url_verification", "challenge": "abc123" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["challenge"], "abc123");
}

#[tokio::test]
async fn slack_replies_deliver_in_order_to_live_stream_and_history() {
    let state = AppState::demo();
    let mut rx = state.subscribe_session("s1".to_string()).await;
    let app = build_router(state);

    // Visitor starts thread
    let r1 = app
        .clone()
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "s1", "user_name": "Alice", "text": "Need help" }),
        ))
        .await
        .unwrap();
    let thread_ts = json_body(r1).await["thread_ts"].as_str().unwrap().to_string();

    // Two Slack replies in the same thread
    for (idx, text) in ["First reply", "Second reply"].iter().enumerate() {
        let res = app
            .clone()
            .oneshot(post_json(
                "/slack/events",
                json!({
                    "type": "event_callback",
                    "event": {
                        "type": "message",
                        "thread_ts": thread_ts,
                        "ts": format!("999999.00000{idx}"),
                        "user_name": "Tim",
                        "text": text
                    }
                }),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    // Live SSE channel received both in order
    let m1: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
    let m2: Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
    assert_eq!(m1["text"], "First reply");
    assert_eq!(m1["from_slack"], true);
    assert_eq!(m2["text"], "Second reply");

    // History has 1 user message + 2 Slack replies
    let hist_res = app
        .oneshot(
            Request::builder()
                .uri("/history/s1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let msgs = json_body(hist_res).await["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0]["from_slack"], false);
    assert_eq!(msgs[1]["text"], "First reply");
    assert_eq!(msgs[2]["text"], "Second reply");
}

#[tokio::test]
async fn ignores_bot_echo_subtypes_top_level_and_wrong_channel() {
    let state = AppState::new(None, None, Some("C_EXPECTED".into()));
    let mut rx = state.subscribe_session("s1".to_string()).await;
    let app = build_router(state);

    let r1 = app
        .clone()
        .oneshot(post_json(
            "/send",
            json!({ "session_id": "s1", "user_name": "Alice", "text": "Hi" }),
        ))
        .await
        .unwrap();
    let thread_ts = json_body(r1).await["thread_ts"].as_str().unwrap().to_string();

    let ignored_events = vec![
        // 1. Bot echo (has bot_id)
        json!({ "channel": "C_EXPECTED", "thread_ts": thread_ts, "ts": "1.1", "bot_id": "B123", "text": "bot echo" }),
        // 2. Message subtype (edit/join)
        json!({ "channel": "C_EXPECTED", "thread_ts": thread_ts, "ts": "1.2", "subtype": "message_changed", "text": "edited" }),
        // 3. Top-level channel chatter (no thread_ts)
        json!({ "channel": "C_EXPECTED", "ts": "1.3", "text": "random channel msg" }),
        // 4. Parent message itself (ts == thread_ts)
        json!({ "channel": "C_EXPECTED", "thread_ts": thread_ts, "ts": thread_ts, "text": "parent" }),
        // 5. Wrong channel
        json!({ "channel": "C_OTHER", "thread_ts": thread_ts, "ts": "1.4", "text": "wrong channel" }),
    ];

    for ev in ignored_events {
        let res = app
            .clone()
            .oneshot(post_json("/slack/events", json!({ "type": "event_callback", "event": ev })))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    assert!(rx.try_recv().is_err(), "none of the filtered events should reach the browser");
}

#[tokio::test]
async fn ui_and_static_assets_serve_correctly() {
    let app = build_router(AppState::demo());
    for (uri, expected_snippet) in [
        ("/", "/static/app.js"),
        ("/slack", "Slack Simulator"),
        ("/static/styles.css", ".composer"),
        ("/static/app.js", "EventSource"),
    ] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "route {uri} failed");
        let text = String::from_utf8(
            res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        )
        .unwrap();
        assert!(text.contains(expected_snippet), "route {uri} missing {expected_snippet}");
    }
}
