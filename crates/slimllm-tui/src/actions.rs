//! What the event loop does for an action: clipboard, requests and saving.

use super::*;
use slimllm_core::chat::{Finish, StreamEvent};

/// The system clipboard, opened on first use.
#[derive(Default)]
pub(super) struct Clipboard(Option<arboard::Clipboard>);

impl Clipboard {
    fn open(&mut self) -> std::result::Result<&mut arboard::Clipboard, arboard::Error> {
        if self.0.is_none() {
            self.0 = Some(arboard::Clipboard::new()?);
        }
        self.0.as_mut().ok_or(arboard::Error::ClipboardNotSupported)
    }

    pub(super) fn copy(&mut self, app: &mut App, text: String) {
        if let Err(error) = self.open().and_then(|c| c.set_text(text)) {
            app.push(Role::Info, format!("Could not copy: {error}"));
        }
    }

    pub(super) fn paste(&mut self, app: &mut App) {
        match self.open().and_then(arboard::Clipboard::get_text) {
            Ok(text) => app.insert_text(&text),
            // Nothing textual on the clipboard.
            Err(arboard::Error::ContentNotAvailable) => {}
            Err(error) => app.push(Role::Info, format!("Could not paste: {error}")),
        }
    }
}

/// `/cd`: moves the full-access tools to another folder.
pub(super) fn change_dir(app: &mut App, full_access: &mut Option<FullAccess>, folder: &str) {
    let Some(current) = full_access else {
        return app.push(
            Role::Info,
            "/cd works in the full-access CLI (the app's CLI button).",
        );
    };
    match current.change_dir(folder) {
        Ok(next) => {
            app.push(Role::Info, next.notice.clone());
            *current = next;
        }
        Err(message) => app.push(Role::Info, message),
    }
}

/// Sends one request and forwards its events. Runs as its own task so the UI stays
/// responsive and Esc can abort it.
pub(super) async fn answer(
    client: Arc<ChatClient>,
    settings: ClientSettings,
    outgoing: Outgoing,
    tx: ReplySender,
    mut interjections: mpsc::UnboundedReceiver<String>,
) {
    let id = outgoing.id;
    let send = |reply| {
        let _ = tx.send((id, reply));
    };
    let mut request = outgoing.request;
    if request.model.is_none() {
        match auto_model(&settings).await {
            Ok(model) => {
                send(Reply::ModelChosen(model.clone()));
                request.model = Some(model);
            }
            Err(error) => {
                interjections.close();
                return send(Reply::Failed(error.to_string()));
            }
        }
    }

    loop {
        // Notes typed while the model was loading are included before generation starts.
        while let Ok(text) = interjections.try_recv() {
            let merged = request.append_interjection("", &text);
            send(Reply::Interjected { text, merged });
        }

        let mut stream = match client.stream(&request).await {
            Ok(stream) => stream,
            Err(error) => {
                interjections.close();
                return send(Reply::Failed(error.to_string()));
            }
        };
        let mut answer = String::new();
        let mut finish = Finish::default();
        let mut interjected = false;
        let mut receive_interjections = true;

        enum Next {
            Message(Option<String>),
            Event(Option<slimllm_core::Result<StreamEvent>>),
        }

        loop {
            let next = if receive_interjections {
                tokio::select! {
                    biased;
                    message = interjections.recv() => Next::Message(message),
                    event = stream.next() => Next::Event(event),
                }
            } else {
                Next::Event(stream.next().await)
            };
            match next {
                Next::Message(Some(text)) => {
                    let merged = request.append_interjection(&answer, &text);
                    send(Reply::Interjected { text, merged });
                    interjected = true;
                    break;
                }
                Next::Message(None) => receive_interjections = false,
                Next::Event(Some(Ok(StreamEvent::Content(piece)))) => {
                    answer.push_str(&piece);
                    send(Reply::Event(StreamEvent::Content(piece)));
                }
                Next::Event(Some(Ok(StreamEvent::Done(done)))) => {
                    finish = done;
                    break;
                }
                Next::Event(Some(Ok(event))) => send(Reply::Event(event)),
                Next::Event(Some(Err(error))) => {
                    interjections.close();
                    return send(Reply::Failed(error.to_string()));
                }
                Next::Event(None) => break,
            }
        }

        if interjected {
            continue;
        }

        request
            .messages
            .push(slimllm_core::chat::WireMessage::new("assistant", answer));
        let mut queued = false;
        while let Ok(text) = interjections.try_recv() {
            let merged = request.append_interjection("", &text);
            send(Reply::Interjected { text, merged });
            queued = true;
        }
        if queued {
            continue;
        }

        send(Reply::Event(StreamEvent::Done(finish)));
        return;
    }
}

/// Starts a `GET /models` fetch unless one is still running. Its result updates the
/// picker and the model's loading status.
pub(super) fn fetch_models(
    router: &Arc<RouterClient>,
    tx: &ReplySender,
    running: &mut Option<JoinHandle<()>>,
) {
    if running.as_ref().is_some_and(|task| !task.is_finished()) {
        return;
    }
    let (router, tx) = (router.clone(), tx.clone());
    *running = Some(tokio::spawn(async move {
        let result = router.models().await.map_err(|error| error.to_string());
        let _ = tx.send((0, Reply::Models(result)));
    }));
}

/// The last save before leaving. `/exit` or Ctrl-D during an answer keeps what arrived.
pub(super) fn quit(app: &mut App, store: &dyn ChatStore) {
    if app.streaming.is_some() {
        app.end_without_answer();
    }
    save(app, store);
}

/// Saves the current chat when it changed; a failure is shown in the chat, never fatal.
pub(super) fn save(app: &mut App, store: &dyn ChatStore) {
    if let Some(mut old) = app.old_chat.take()
        && let Err(error) = store.save(&mut old)
    {
        app.push(Role::Info, format!("Could not save the full chat: {error}"));
    }
    let Some(mut chat) = app.take_save() else {
        return;
    };
    match store.save(&mut chat) {
        Ok(()) => app.chat.updated = chat.updated,
        Err(error) => app.push(Role::Info, format!("Could not save the chat: {error}")),
    }
}

/// Writes the system prompts file; an error is shown on their screen or in the chat.
pub(super) fn save_presets(app: &mut App, path: &Path) {
    if let Err(error) = app.presets.save(path) {
        let message = format!("Could not save system prompts: {error}");
        match app.preset_screen.as_mut() {
            Some(screen) => screen.error = Some(message),
            None => app.push(Role::Info, message),
        }
    }
}

/// Chat list work. File operations are small and local, so they run in the loop.
pub(super) fn chats_action(app: &mut App, store: &dyn ChatStore, action: ChatsAction) {
    // Save first so the list and a reopened chat show the latest state.
    save(app, store);
    let result = match action {
        ChatsAction::List => Ok(()),
        ChatsAction::Open(id) => match store.load(&id) {
            Ok(chat) => return app.open_chat(chat),
            Err(error) => Err(error),
        },
        ChatsAction::Delete(id) => store.delete(&id),
        ChatsAction::Rename { id, title } => store.load(&id).and_then(|mut chat| {
            chat.title = title;
            store.save(&mut chat)
        }),
    };
    let listed = result
        .and_then(|()| store.list())
        .map_err(|error| error.to_string());
    app.on_chat_list(listed);
}
