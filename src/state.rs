use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    env,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, RwLock};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessage {
    pub sender: String,
    pub text: String,
    pub ts: String,
    pub from_slack: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SimThread {
    pub thread_ts: String,
    pub session_id: String,
    pub user_name: String,
    pub messages: Vec<ChatMessage>,
}

#[derive(Deserialize)]
pub struct SendMsg {
    pub session_id: String,
    pub user_name: Option<String>,
    pub text: String,
}

pub struct AppState {
    pub http: reqwest::Client,
    pub slack_bot_token: Option<String>,
    pub slack_app_token: Option<String>,
    pub channel_id: Option<String>,
    pub seq: AtomicU64,
    pub session_to_thread: RwLock<HashMap<String, String>>,
    pub thread_to_session: RwLock<HashMap<String, String>>,
    pub session_users: RwLock<HashMap<String, String>>,
    pub slack_user_names: RwLock<HashMap<String, String>>,
    pub history: RwLock<HashMap<String, Vec<ChatMessage>>>,
    pub channels: RwLock<HashMap<String, broadcast::Sender<String>>>,
    pub slack_sim_tx: broadcast::Sender<String>,
}

impl AppState {
    pub fn new(
        slack_bot_token: Option<String>,
        slack_app_token: Option<String>,
        channel_id: Option<String>,
    ) -> Arc<Self> {
        let (slack_sim_tx, _) = broadcast::channel(64);
        Arc::new(Self {
            http: reqwest::Client::new(),
            slack_bot_token,
            slack_app_token,
            channel_id,
            seq: AtomicU64::new(1),
            session_to_thread: RwLock::default(),
            thread_to_session: RwLock::default(),
            session_users: RwLock::default(),
            slack_user_names: RwLock::default(),
            history: RwLock::default(),
            channels: RwLock::default(),
            slack_sim_tx,
        })
    }

    pub fn demo() -> Arc<Self> {
        Self::new(None, None, None)
    }

    pub fn next_ts(&self) -> String {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        format!("{secs}.{n:06}")
    }

    pub fn is_live_slack(&self) -> bool {
        self.slack_bot_token.is_some() && self.channel_id.is_some()
    }

    pub fn is_socket_mode(&self) -> bool {
        self.is_live_slack() && self.slack_app_token.is_some()
    }

    pub async fn subscribe_session(&self, session_id: String) -> broadcast::Receiver<String> {
        let mut map = self.channels.write().await;
        map.entry(session_id)
            .or_insert_with(|| broadcast::channel(64).0)
            .subscribe()
    }

    pub async fn resolve_slack_user_name(&self, user_id: &str) -> String {
        if let Some(cached) = self.slack_user_names.read().await.get(user_id).cloned() {
            return cached;
        }
        let Some(token) = &self.slack_bot_token else {
            return "Support (Slack)".to_string();
        };
        let resp = self
            .http
            .get("https://slack.com/api/users.info")
            .bearer_auth(token)
            .query(&[("user", user_id)])
            .send()
            .await;

        let display = match resp {
            Ok(r) => {
                let v: Value = r.json().await.unwrap_or_default();
                v.pointer("/user/profile/display_name")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        v.pointer("/user/real_name")
                            .and_then(|s| s.as_str())
                            .filter(|s| !s.is_empty())
                    })
                    .or_else(|| {
                        v.pointer("/user/name")
                            .and_then(|s| s.as_str())
                            .filter(|s| !s.is_empty())
                    })
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "Support (Slack)".to_string())
            }
            Err(_) => "Support (Slack)".to_string(),
        };

        self.slack_user_names
            .write()
            .await
            .insert(user_id.to_string(), display.clone());
        display
    }

    pub async fn broadcast_sim_snapshot(&self) {
        let threads = self.get_sim_threads().await;
        if let Ok(json_str) = serde_json::to_string(&threads) {
            let _ = self.slack_sim_tx.send(json_str);
        }
    }

    pub async fn get_sim_threads(&self) -> Vec<SimThread> {
        let t2s = self.thread_to_session.read().await;
        let users = self.session_users.read().await;
        let hist = self.history.read().await;
        let mut out: Vec<SimThread> = t2s
            .iter()
            .map(|(thread_ts, session_id)| SimThread {
                thread_ts: thread_ts.clone(),
                session_id: session_id.clone(),
                user_name: users
                    .get(session_id)
                    .cloned()
                    .unwrap_or_else(|| "Visitor".to_string()),
                messages: hist.get(session_id).cloned().unwrap_or_default(),
            })
            .collect();
        out.sort_by(|a, b| a.thread_ts.cmp(&b.thread_ts));
        out
    }
}

pub fn read_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.contains("your-"))
}

pub fn load_dotenv() {
    if dotenvy::dotenv().is_ok() {
        return;
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let _ = dotenvy::from_path(dir.join(".env"));
        }
    }
}
