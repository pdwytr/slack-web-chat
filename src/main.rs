use slack_web_chat_demo::{
    build_router,
    slack::run_socket_mode,
    state::{load_dotenv, read_env, AppState},
};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    load_dotenv();

    let slack_bot_token = read_env("SLACK_BOT_TOKEN");
    let slack_app_token = read_env("SLACK_APP_TOKEN");
    let channel_id = read_env("SLACK_CHANNEL_ID");
    let host = read_env("APP_HOST").unwrap_or_else(|| "127.0.0.1".to_string());
    let port = read_env("APP_PORT").unwrap_or_else(|| "3199".to_string());

    let state = AppState::new(slack_bot_token, slack_app_token, channel_id);

    let mode = if state.is_socket_mode() {
        let socket_state = Arc::clone(&state);
        tokio::spawn(async move {
            run_socket_mode(socket_state).await;
        });
        "LIVE SLACK (Socket Mode)"
    } else if state.is_live_slack() {
        "LIVE SLACK (Webhook /slack/events)"
    } else {
        "DEMO SIMULATOR (/slack)"
    };

    let app = build_router(state);
    let addr = format!("{host}:{port}");
    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap();
    println!("Slack Web Chat Demo running on http://{addr} [{mode}]");
    println!("  Website chat:    http://{addr}/?user=Alice");
    println!("  Slack simulator: http://{addr}/slack");
    axum::serve(listener, app).await.unwrap();
}
