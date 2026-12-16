const params = new URLSearchParams(location.search);
const userInput = document.getElementById('username');
if (params.get('user')) userInput.value = params.get('user');

const storageKey = 'slack_chat_sid_' + userInput.value.toLowerCase();
let sessionId = params.get('session') || sessionStorage.getItem(storageKey);
if (!sessionId) {
  sessionId = crypto.randomUUID();
  sessionStorage.setItem(storageKey, sessionId);
}

const log = document.getElementById('log');
const empty = document.getElementById('empty');
const threadInfo = document.getElementById('thread-info');
const statusEl = document.getElementById('status');
const modeEl = document.getElementById('mode');

function appendMsg(m) {
  if (empty) empty.remove();
  const div = document.createElement('div');
  div.className = 'msg ' + (m.from_slack ? 'slack' : 'user');
  const who = document.createElement('div');
  who.className = 'who';
  who.textContent = m.sender;
  const body = document.createElement('div');
  body.textContent = m.text;
  div.appendChild(who);
  div.appendChild(body);
  log.appendChild(div);
  log.scrollTop = log.scrollHeight;
}

function appendErr(text) {
  if (empty) empty.remove();
  const div = document.createElement('div');
  div.className = 'msg err';
  div.textContent = 'Error: ' + text;
  log.appendChild(div);
  log.scrollTop = log.scrollHeight;
}

fetch('/history/' + sessionId)
  .then((r) => r.json())
  .then((data) => {
    if (data.socket_mode) {
      modeEl.textContent = 'Live Slack';
      modeEl.style.background = '#6366f1';
    } else if (data.live_slack) {
      modeEl.textContent = 'Slack Webhook';
      modeEl.style.background = '#6366f1';
    } else {
      modeEl.textContent = 'Local Demo';
    }
    if (data.thread_ts) threadInfo.textContent = 'Thread: ' + data.thread_ts;
    (data.messages || []).forEach(appendMsg);
  });

const es = new EventSource('/events/' + sessionId);
es.onopen = () => {
  statusEl.textContent = 'SSE Connected';
  statusEl.style.background = '#10b981';
};
es.onerror = () => {
  statusEl.textContent = 'Reconnecting...';
  statusEl.style.background = '#f59e0b';
};
es.onmessage = (e) => {
  appendMsg(JSON.parse(e.data));
};

document.getElementById('form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const input = document.getElementById('msg');
  const text = input.value.trim();
  if (!text) return;
  input.value = '';
  const res = await fetch('/send', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      session_id: sessionId,
      user_name: userInput.value.trim() || 'Visitor',
      text,
    }),
  });
  const data = await res.json();
  if (data.ok) {
    threadInfo.textContent = 'Thread: ' + data.thread_ts;
    appendMsg(data.message);
  } else {
    appendErr(data.error || 'Failed to send to Slack');
  }
});
