use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageAction {
    Send,
    /// Make the box's message when the pictures before it are done.
    Enqueue,
    /// The same for words from MCP, as a new conversation.
    Queue {
        prompt: String,
    },
    /// Take the waiting picture at this place out of the queue.
    Unqueue(usize),
    /// Go on with a queue that stopped.
    QueueGo,
    Stop,
    Upscale {
        turn: String,
        factor: u32,
    },
    Fork {
        turn: String,
    },
    /// Load the picture model into the graphics card ahead of time.
    Load,
    /// Give the graphics card back.
    Unload,
    Retry {
        turn: String,
    },
    /// Delete a picture and its message, and put the words back in the prompt box.
    Undo {
        turn: String,
    },
    /// A better-quality version of a finished picture (`None`: the latest one).
    Improve {
        turn: Option<String>,
    },
    New,
    Open {
        id: String,
    },
    Save {
        turn: String,
    },
    Attach,
    Dropped(Vec<PathBuf>),
    Pasted(std::sync::Arc<eframe::egui::ColorImage>),
    /// Show the Output folder in the file manager.
    OpenFolder,
    /// Pick the Output folder, then copy the pictures that have no copy there yet.
    PickOutput,
    /// "Copy missing pictures now".
    CopyMissing,
    /// The Images screen opened: try failed copies again, saying nothing when none are due.
    RetryCopies,
    Rename {
        id: String,
        title: String,
    },
    /// The row menu's Delete: asks first.
    AskDelete {
        id: String,
    },
    /// Clear history: asks first.
    AskClearAll,
    /// Confirmed: deletes once the pictures are safe in the Output folder.
    Delete {
        id: String,
    },
    /// Confirmed Clear history.
    ClearAll,
    /// Refresh installed image models.
    Refresh,
    AddModel,
    SelectModel(String),
}
