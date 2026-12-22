//! What keys and Enter do in the main chat screen.

use super::*;

impl App {
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        // Windows also reports key releases; acting on them would type every key twice.
        if key.kind == KeyEventKind::Release {
            return Action::None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Questions from MCP servers and the tool loop come first: something waits for them.
        if self.server_requests.active.is_some() {
            return self.server_request_key(key.code, ctrl);
        }
        if self.tools.approval.is_some() {
            return self.approval_key(key.code, ctrl);
        }
        if self.tools.screen.is_some() {
            return self.mcp_key(key.code, ctrl);
        }
        if self.pick.is_some() {
            return self.pick_key(key.code, ctrl);
        }
        if self.picker.is_some() {
            return self.picker_key(key.code, ctrl);
        }
        if self.chat_list.is_some() {
            return self.chat_list_key(key.code, ctrl);
        }
        if self.preset_screen.is_some() {
            return self.preset_key(key.code, ctrl);
        }
        if let Some(scroll) = self.help.as_mut() {
            match keys::command(Context::Help, key.code, ctrl) {
                Some(Command::Up) => *scroll = scroll.saturating_sub(1),
                Some(Command::Down) => *scroll = (*scroll + 1).min(keys::help_lines().len()),
                Some(Command::Close) => self.help = None,
                Some(Command::StopOrQuit) => return self.stop_or_quit(),
                _ => {}
            }
            return Action::None;
        }
        if !ctrl
            && self.slash_open()
            && let Some(action) = self.slash_key(key.code)
        {
            return action;
        }
        // `?` opens the help only when it cannot be part of a message.
        if key.code == KeyCode::Char('?') && !ctrl && self.input.is_empty() {
            self.help = Some(0);
            return Action::None;
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if let Some(action) = self.edit_key(key.code, ctrl, shift) {
            self.chat_selection = None;
            return action;
        }
        let page = self.view.get().height.saturating_sub(1).max(1);
        let Some(command) = keys::command(Context::Chat, key.code, ctrl) else {
            if let (KeyCode::Char(c), false) = (key.code, ctrl) {
                self.chat_selection = None;
                self.insert_text(c.encode_utf8(&mut [0; 4]));
            }
            return Action::None;
        };
        match command {
            Command::OpenModels => {
                self.picker = Some(Picker::default());
                return Action::FetchModels;
            }
            Command::OpenPresets => self.preset_screen = Some(PresetScreen::default()),
            Command::OpenChats => {
                self.chat_list = Some(ChatListScreen::default());
                return Action::Chats(ChatsAction::List);
            }
            Command::Help => self.help = Some(0),
            Command::OpenMcp => {
                self.tools.screen = Some(0);
                return Action::FetchMcp;
            }
            Command::ToggleToolBlocks => self.tools.expanded = !self.tools.expanded,
            Command::OpenResources => self.open_pick(PickKind::Resources),
            Command::OpenPrompts => self.open_pick(PickKind::Prompts),
            Command::StopOrQuit if ctrl => return self.copy_or_stop(),
            Command::StopOrQuit => return self.escape(),
            Command::SelectAll => self.select_all(),
            Command::ClearInput => self.clear_input(),
            Command::DeleteWord => self.delete_word(false),
            Command::Cut => return self.cut(),
            Command::Paste => return Action::Paste,
            Command::Send => return self.submit(),
            Command::PageUp => {
                self.scroll_back = (self.scroll_back + page).min(self.view.get().max_scroll);
            }
            Command::PageDown => self.scroll_back = self.scroll_back.saturating_sub(page),
            Command::DeleteBack if !self.delete_selection() && self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte_index();
                self.input.remove(at);
            }
            Command::DeleteForward
                if !self.delete_selection() && self.cursor < self.input_len() =>
            {
                let at = self.byte_index();
                self.input.remove(at);
            }
            _ => {}
        }
        Action::None
    }

    pub(crate) fn stop_or_quit(&mut self) -> Action {
        if self.streaming.is_some() {
            Action::Cancel
        } else {
            Action::Quit
        }
    }

    pub(crate) fn submit(&mut self) -> Action {
        let text = self.input.trim().to_owned();
        if text.is_empty() {
            return Action::None;
        }
        if text.starts_with('/') {
            self.clear_input();
            return self.command(&text);
        }

        let blocks: String = self
            .attachments
            .drain(..)
            .map(|a| attachment_block(&a))
            .collect();
        let text = format!("{blocks}{text}");
        if self.streaming.is_some() {
            return Action::Interject(text);
        }

        self.clear_input();
        if !self.tool_loop && self.should_auto_compact() {
            return self.compact_then_send(text);
        }
        let user_start = self.lines.len();
        self.push(Role::User, text);
        self.active_turn_start = Some(user_start);
        let messages = self.history();
        self.push(Role::Assistant, "");
        self.next_id += 1;
        self.streaming = Some(self.next_id);
        let mut params = serde_json::Map::new();
        // The engine then reports the context's fill with every piece of the answer.
        params.insert("timings_per_token".into(), true.into());
        Action::Send(Outgoing {
            id: self.next_id,
            request: ChatRequest {
                model: self.settings.model.clone(),
                messages,
                params,
            },
            approvals: self.tools.approvals.clone(),
            disabled_tools: self.tools.disabled.clone(),
            window: self.context.map(|c| Window {
                size: c.size,
                used: self.counted_here(),
            }),
        })
    }
}
