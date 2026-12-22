//! The state and backend together against the in-process mock engine (no window).

use std::sync::Arc;
use std::time::Duration;

use slimllm_core::chats::{Chat, ChatList, ChatSummary};
use slimllm_core::client::ClientSettings;

use super::*;
use crate::state::{GuiState, Role};

/// A mock engine on a free port and a state + backend talking to it.
pub(crate) async fn setup(model: Option<&str>) -> (GuiState, Backend, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let settings = ClientSettings {
        base_url: url.clone(),
        api_key: None,
        model: model.map(str::to_owned),
    };
    let backend = Backend::new(
        Handle::current(),
        &settings,
        Arc::new(|| {}),
        memory_store(),
    )
    .unwrap();
    (GuiState::new(settings), backend, url)
}

/// A reply channel that counts how often it woke the window (background reporters).
pub(crate) fn reply_channel() -> (
    ReplySender,
    mpsc::UnboundedReceiver<(u64, Reply)>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let wake: Wake = Arc::new(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    (ReplySender { tx, wake }, rx, wakes)
}

/// Applies replies until `done` holds (fails after 10 s).
pub(crate) async fn until(
    state: &mut GuiState,
    backend: &mut Backend,
    done: impl Fn(&GuiState) -> bool,
) {
    let wait = async {
        while !done(state) {
            assert!(backend.next(state).await, "reply channel closed");
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .expect("timed out waiting for the state");
}

pub(crate) fn ask(state: &mut GuiState, backend: &mut Backend, text: &str) {
    state.input = text.into();
    let action = state.submit().expect("submit sends");
    backend.perform(state, action);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_answer_arrives() {
    let (mut state, mut backend, _) = setup(None).await;
    ask(&mut state, &mut backend, "hello");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    let last = state.lines.last().unwrap();
    assert_eq!(last.role, Role::Assistant);
    assert!(!last.text.is_empty(), "answer text streamed in");
    // No model was chosen, so the backend asked the router for one.
    assert!(state.settings.model.is_some());
    assert!(state.tokens_per_sec.is_some());
}

/// `GET` over plain TCP (keeps reqwest out of this crate's dependencies).
async fn get_json(url: &str) -> serde_json::Value {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut socket = tokio::net::TcpStream::connect(host).await.unwrap();
    let head = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    socket.write_all(head.as_bytes()).await.unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).await.unwrap();
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_mid_stream_keeps_the_partial_answer_and_closes_the_connection() {
    let (mut state, mut backend, url) = setup(Some("mock-model")).await;
    // `SLOW` streams 100 chunks 50 ms apart (5 s).
    ask(&mut state, &mut backend, "SLOW");
    until(&mut state, &mut backend, |s| {
        s.lines.last().is_some_and(|l| l.text.len() >= 2)
    })
    .await;
    let started = std::time::Instant::now();
    let action = state.stop().expect("stop while streaming");
    backend.perform(&mut state, action);
    assert_eq!(state.streaming, None);
    assert!(state.stop().is_none(), "nothing left to stop");
    let n = state.lines.len();
    assert_eq!(state.lines[n - 1].text, "Cancelled.");
    assert_eq!(state.lines[n - 2].role, Role::Assistant);
    let partial = state.lines[n - 2].text.clone();
    assert!(!partial.is_empty() && state.input.is_empty());
    loop {
        let stats = get_json(&format!("{url}/mock/stats")).await;
        if stats["cancelled"] == 1 {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "no cancel: {stats}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Nothing more arrives for the cancelled request.
    backend.poll(&mut state);
    assert_eq!(state.lines[n - 2].text, partial);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_down_puts_the_question_back() {
    // Bind and drop a listener to get a port nobody listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let settings = ClientSettings {
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: None,
        model: Some("m".into()),
    };
    let mut backend = Backend::new(
        Handle::current(),
        &settings,
        Arc::new(|| {}),
        memory_store(),
    )
    .unwrap();
    let mut state = GuiState::new(settings);
    ask(&mut state, &mut backend, "are you there?");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    assert_eq!(state.input, "are you there?");
    let last = state.lines.last().unwrap();
    assert_eq!(last.role, Role::Info);
    assert!(last.text.starts_with("Error: "), "{}", last.text);
    assert!(state.lines.iter().all(|l| l.role != Role::User));
}

#[tokio::test(flavor = "multi_thread")]
async fn turns_build_the_history() {
    let (mut state, mut backend, _) = setup(Some("mock-model")).await;
    ask(&mut state, &mut backend, "first");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    // `COUNT` answers with the number of messages the server received.
    ask(&mut state, &mut backend, "COUNT");
    until(&mut state, &mut backend, |s| s.streaming.is_none()).await;
    assert!(state.lines.last().unwrap().text.contains('3'));
}

/// Chats kept in memory, for tests that do not look at saved files.
#[derive(Default)]
pub(crate) struct MemoryStore(std::cell::RefCell<Vec<Chat>>);

pub(crate) fn memory_store() -> Box<dyn ChatStore> {
    Box::new(MemoryStore::default())
}

impl ChatStore for MemoryStore {
    fn list(&self) -> slimllm_core::Result<ChatList> {
        let chats = self.0.borrow();
        Ok(ChatList {
            chats: chats
                .iter()
                .map(|c| ChatSummary {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    model: c.model.clone(),
                    updated: c.updated.clone(),
                    message_count: c.messages.len(),
                })
                .collect(),
            problems: Vec::new(),
        })
    }

    fn load(&self, id: &str) -> slimllm_core::Result<Chat> {
        let chats = self.0.borrow();
        let chat = chats.iter().find(|c| c.id == id);
        chat.cloned()
            .ok_or_else(|| slimllm_core::Error::Message(format!("no chat {id}")))
    }

    fn save(&self, chat: &mut Chat) -> slimllm_core::Result<()> {
        let mut chats = self.0.borrow_mut();
        chats.retain(|c| c.id != chat.id);
        chats.push(chat.clone());
        Ok(())
    }

    fn delete(&self, id: &str) -> slimllm_core::Result<()> {
        self.0.borrow_mut().retain(|c| c.id != id);
        Ok(())
    }
}
