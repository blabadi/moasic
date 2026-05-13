use std::{
    collections::HashMap,
    io::{self, stdout},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};

use crate::{
    commands::{AppCommand, command_help, parse_command},
    layout::{PaneId, SplitAxis},
    model::{PaneState, SessionId, SessionState},
    runtime::{PtyRuntime, RuntimeEvent},
    state::{self, LoadOutcome, PersistedSession, PersistedWorkspace},
};

enum InputMode {
    Normal,
    Command { input: String },
}

pub struct App {
    runtime: PtyRuntime,
    sessions: Vec<SessionState>,
    active_session_idx: usize,
    next_session_id: SessionId,
    next_pane_id: PaneId,
    shell: String,
    input_mode: InputMode,
    status_message: String,
    should_quit: bool,
    pane_rects: HashMap<PaneId, Rect>,
}

pub fn run() -> Result<()> {
    let mut terminal = setup_terminal()?;
    let mut app = App::new()?;
    let run_result = app.run_loop(&mut terminal);
    let save_result = app.save_workspace();
    let restore_result = restore_terminal();

    run_result.and(save_result).and(restore_result)
}

impl App {
    fn new() -> Result<Self> {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());
        let mut app = Self {
            runtime: PtyRuntime::new(),
            sessions: Vec::new(),
            active_session_idx: 0,
            next_session_id: 1,
            next_pane_id: 1,
            shell,
            input_mode: InputMode::Normal,
            status_message: String::from("Press Ctrl+g for commands"),
            should_quit: false,
            pane_rects: HashMap::new(),
        };
        match state::load_workspace()? {
            LoadOutcome::Missing => app.create_session("session-1".to_string())?,
            LoadOutcome::Loaded(snapshot) => {
                if let Err(err) = app.restore_workspace(snapshot) {
                    eprintln!("{err:#}");
                    app.status_message = format!("Restore failed; started clean: {err}");
                    app.create_session("session-1".to_string())?;
                }
            }
            LoadOutcome::Invalid(message) => {
                eprintln!("{message}");
                app.status_message = format!("State ignored: {message}");
                app.create_session("session-1".to_string())?;
            }
        }
        Ok(app)
    }

    fn run_loop(&mut self, terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
        loop {
            self.handle_runtime_events();
            terminal.draw(|frame| self.render(frame))?;
            self.sync_pane_sizes()?;

            if self.should_quit {
                break;
            }

            if event::poll(Duration::from_millis(16))? {
                match event::read()? {
                    Event::Key(key) => self.handle_key_event(key)?,
                    Event::Mouse(mouse) => self.handle_mouse_event(mouse)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn handle_runtime_events(&mut self) {
        for event in self.runtime.drain_events() {
            match event {
                RuntimeEvent::PaneOutput { pane_id, data } => {
                    if let Some(pane) = self.find_pane_mut(pane_id) {
                        pane.buffer.append_bytes(&data);
                    }
                }
                RuntimeEvent::PaneExited { pane_id } => {
                    if let Some(pane) = self.find_pane_mut(pane_id) {
                        pane.buffer.append_bytes(b"\n[process exited]\n");
                    }
                }
            }
        }
    }

    fn handle_key_event(&mut self, key: KeyEvent) -> Result<()> {
        if key.kind != KeyEventKind::Press {
            return Ok(());
        }

        match &mut self.input_mode {
            InputMode::Command { input } => match key.code {
                KeyCode::Esc => {
                    self.input_mode = InputMode::Normal;
                    self.status_message = String::from("Command cancelled");
                }
                KeyCode::Enter => {
                    let command = input.trim().to_string();
                    self.input_mode = InputMode::Normal;
                    if command.is_empty() {
                        self.status_message = String::from("No command executed");
                    } else if let Err(err) = self.execute_command(&command) {
                        self.status_message = format!("Command failed: {err}");
                    }
                }
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(c) => {
                    input.push(c);
                }
                _ => {}
            },
            InputMode::Normal => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    match key.code {
                        KeyCode::PageUp => {
                            let offset = self.scroll_focused_pane_up(6)?;
                            self.status_message = format!("Scrollback: +{offset}");
                            return Ok(());
                        }
                        KeyCode::PageDown => {
                            let offset = self.scroll_focused_pane_down(6)?;
                            self.status_message = if offset == 0 {
                                "Scrollback: live output".to_string()
                            } else {
                                format!("Scrollback: +{offset}")
                            };
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    match key.code {
                        KeyCode::Char('g') => {
                            self.input_mode = InputMode::Command {
                                input: String::new(),
                            };
                            self.status_message = format!("Commands: {}", command_help());
                            return Ok(());
                        }
                        KeyCode::Char('q') => {
                            self.should_quit = true;
                            return Ok(());
                        }
                        _ => {}
                    }
                }

                if let Some(pane_id) = self.active_pane_id() {
                    let bytes = if key.code == KeyCode::Backspace {
                        vec![self.runtime.erase_byte_for_pane(pane_id)]
                    } else {
                        key_event_to_bytes(key)
                    };
                    if !bytes.is_empty() {
                        self.runtime
                            .write_to_pane(pane_id, &bytes)
                            .context("Failed to send input to pane")?;
                        if let Some(pane) = self.active_session_mut()?.panes.get_mut(&pane_id) {
                            pane.buffer.reset_scrollback();
                        }
                    }
                }
            }
        }

        Ok(())
    }

    fn handle_mouse_event(&mut self, mouse: MouseEvent) -> Result<()> {
        if !matches!(self.input_mode, InputMode::Normal) {
            return Ok(());
        }

        let pane_under_cursor = self.pane_at(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(pane_id) = pane_under_cursor {
                    if let Ok(session) = self.active_session_mut() {
                        session.focused_pane = pane_id;
                    }
                }
            }
            MouseEventKind::ScrollUp => {
                let target = pane_under_cursor.or(self.active_pane_id());
                if let Some(pane_id) = target {
                    let offset = self.scroll_pane_up(pane_id, 3)?;
                    if let Ok(session) = self.active_session_mut() {
                        session.focused_pane = pane_id;
                    }
                    self.status_message = format!("Scrollback: +{offset}");
                }
            }
            MouseEventKind::ScrollDown => {
                let target = pane_under_cursor.or(self.active_pane_id());
                if let Some(pane_id) = target {
                    let offset = self.scroll_pane_down(pane_id, 3)?;
                    if let Ok(session) = self.active_session_mut() {
                        session.focused_pane = pane_id;
                    }
                    self.status_message = if offset == 0 {
                        "Scrollback: live output".to_string()
                    } else {
                        format!("Scrollback: +{offset}")
                    };
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn execute_command(&mut self, command: &str) -> Result<()> {
        match parse_command(command) {
            Ok(AppCommand::Split(axis)) => {
                self.split_active_pane(axis)?;
                self.status_message = format!("Split pane ({axis:?})");
            }
            Ok(AppCommand::ClosePane) => {
                self.close_active_pane()?;
                self.status_message = String::from("Closed focused pane");
            }
            Ok(AppCommand::FocusNext) => {
                self.active_session_mut()?.focus_next();
                self.status_message = String::from("Focused next pane");
            }
            Ok(AppCommand::FocusPaneNumber(pane_number)) => {
                self.active_session_mut()?
                    .focus_pane_number(pane_number)
                    .map_err(anyhow::Error::msg)?;
                self.status_message = format!("Focused pane {pane_number}");
            }
            Ok(AppCommand::NewSession) => {
                let name = format!("session-{}", self.next_session_id);
                self.create_session(name)?;
                self.active_session_idx = self.sessions.len().saturating_sub(1);
                self.status_message = String::from("Created a new session");
            }
            Ok(AppCommand::NextSession) => {
                self.switch_session(1)?;
            }
            Ok(AppCommand::PrevSession) => {
                self.switch_session(-1)?;
            }
            Ok(AppCommand::RenameSession(name)) => {
                self.active_session_mut()?.name = name.clone();
                self.status_message = format!("Renamed session to '{name}'");
            }
            Ok(AppCommand::Quit) => {
                self.should_quit = true;
            }
            Err(err) => return Err(anyhow!(err)),
        }
        Ok(())
    }

    fn split_active_pane(&mut self, axis: SplitAxis) -> Result<()> {
        let focused_pane = self
            .active_pane_id()
            .ok_or_else(|| anyhow!("No focused pane"))?;
        let new_pane_id = self.allocate_pane_id();
        let (rows, cols) = self.pane_size_for_spawn(focused_pane);

        self.runtime
            .spawn_pane(new_pane_id, &self.shell, rows, cols)
            .with_context(|| format!("Failed to spawn pane {new_pane_id}"))?;

        if let Err(err) = self.active_session_mut()?.split_focused(axis, new_pane_id) {
            let _ = self.runtime.kill_pane(new_pane_id);
            return Err(anyhow!(err));
        }
        Ok(())
    }

    fn close_active_pane(&mut self) -> Result<()> {
        let removed = self
            .active_session_mut()?
            .close_focused()
            .map_err(anyhow::Error::msg)?;
        self.runtime
            .kill_pane(removed)
            .with_context(|| format!("Failed to kill pane {removed}"))?;
        Ok(())
    }

    fn switch_session(&mut self, delta: isize) -> Result<()> {
        if self.sessions.is_empty() {
            return Err(anyhow!("No sessions available"));
        }
        let len = self.sessions.len() as isize;
        let current = self.active_session_idx as isize;
        self.active_session_idx = ((current + delta).rem_euclid(len)) as usize;
        let active_name = self.active_session()?.name.clone();
        self.status_message = format!("Switched to session: {active_name}");
        Ok(())
    }

    fn create_session(&mut self, name: String) -> Result<()> {
        let session_id = self.allocate_session_id();
        let pane_id = self.allocate_pane_id();
        self.runtime
            .spawn_pane(pane_id, &self.shell, 24, 80)
            .with_context(|| format!("Failed to create initial pane for session {session_id}"))?;
        let session = SessionState::new(session_id, name, pane_id);
        self.sessions.push(session);
        Ok(())
    }

    fn restore_workspace(&mut self, snapshot: PersistedWorkspace) -> Result<()> {
        if snapshot.sessions.is_empty() {
            return Err(anyhow!("Persisted workspace has no sessions"));
        }

        self.sessions.clear();
        self.active_session_idx = 0;

        let mut max_session_id = 0;
        let mut max_pane_id = 0;

        for persisted_session in snapshot.sessions {
            if persisted_session.layout.leaf_ids().is_empty() {
                return Err(anyhow!(
                    "Session '{}' has a layout with no panes",
                    persisted_session.name
                ));
            }

            let pane_ids = persisted_session.layout.leaf_ids();
            for pane_id in &pane_ids {
                self.runtime.spawn_pane(*pane_id, &self.shell, 24, 80)?;
                max_pane_id = max_pane_id.max(*pane_id);
            }

            let mut panes = HashMap::new();
            for pane_id in pane_ids {
                panes.insert(pane_id, PaneState::new());
            }

            let focused_pane = if panes.contains_key(&persisted_session.focused_pane) {
                persisted_session.focused_pane
            } else {
                persisted_session.layout.first_leaf_id()
            };

            max_session_id = max_session_id.max(persisted_session.id);
            self.sessions.push(SessionState {
                id: persisted_session.id,
                name: persisted_session.name,
                layout: persisted_session.layout,
                focused_pane,
                panes,
            });
        }

        self.next_session_id = max_session_id + 1;
        self.next_pane_id = max_pane_id + 1;

        self.active_session_idx = self
            .sessions
            .iter()
            .position(|s| s.id == snapshot.active_session_id)
            .unwrap_or(0);
        self.status_message = String::from("Restored previous workspace");
        Ok(())
    }

    fn save_workspace(&self) -> Result<()> {
        if self.sessions.is_empty() {
            return Ok(());
        }

        let active_session_id = self.active_session().map(|session| session.id).unwrap_or(0);
        let sessions = self
            .sessions
            .iter()
            .map(|session| PersistedSession {
                id: session.id,
                name: session.name.clone(),
                focused_pane: session.focused_pane,
                layout: session.layout.clone(),
            })
            .collect::<Vec<_>>();

        state::save_workspace(&PersistedWorkspace {
            active_session_id,
            sessions,
        })
    }

    fn render(&mut self, frame: &mut ratatui::Frame) {
        self.pane_rects.clear();
        if self.sessions.is_empty() {
            let empty = Paragraph::new("No sessions. Press Ctrl+g and run `new-session`.").block(
                Block::default()
                    .borders(Borders::ALL)
                    .title("moasic"),
            );
            frame.render_widget(empty, frame.area());
            return;
        }

        let root_constraints = if matches!(self.input_mode, InputMode::Command { .. }) {
            vec![
                Constraint::Min(2),
                Constraint::Length(1),
                Constraint::Length(1),
            ]
        } else {
            vec![Constraint::Min(2), Constraint::Length(1)]
        };
        let chunks = Layout::vertical(root_constraints).split(frame.area());
        let panes_area = chunks[0];

        let session = &self.sessions[self.active_session_idx];
        let pane_number_by_id = session
            .layout
            .leaf_ids()
            .into_iter()
            .enumerate()
            .map(|(idx, pane_id)| (pane_id, idx + 1))
            .collect::<HashMap<PaneId, usize>>();
        let pane_layout = session.layout.rects(panes_area);
        for (pane_id, rect) in pane_layout {
            self.pane_rects.insert(pane_id, rect);
            if let Some(pane) = session.panes.get(&pane_id) {
                let focused = pane_id == session.focused_pane;
                let pane_number = pane_number_by_id.get(&pane_id).copied().unwrap_or(1);
                render_pane(frame, rect, pane, focused, pane_number);
            }
        }

        let tabs = self
            .sessions
            .iter()
            .enumerate()
            .map(|(idx, session)| {
                if idx == self.active_session_idx {
                    format!("[*{}:{}*]", session.id, session.name)
                } else {
                    format!("[{}:{}]", session.id, session.name)
                }
            })
            .collect::<Vec<_>>()
            .join(" ");

        let status_text = format!(
            "{tabs} | {} | Ctrl+g commands | Ctrl+q quit",
            self.status_message
        );
        let status = Paragraph::new(status_text)
            .style(Style::default().fg(Color::Black).bg(Color::Gray))
            .wrap(Wrap { trim: false });
        frame.render_widget(status, chunks[1]);

        if let InputMode::Command { input } = &self.input_mode {
            let cmd = Paragraph::new(Line::from(vec![
                Span::styled(
                    "Command> ",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(input.clone()),
            ]))
            .style(Style::default().fg(Color::White).bg(Color::DarkGray))
            .wrap(Wrap { trim: false });
            frame.render_widget(cmd, chunks[2]);
        }
    }

    fn sync_pane_sizes(&mut self) -> Result<()> {
        let pane_sizes = self
            .pane_rects
            .iter()
            .map(|(&pane_id, rect)| (pane_id, *rect))
            .collect::<Vec<_>>();
        for (pane_id, rect) in pane_sizes {
            let rows = rect.height.saturating_sub(2).max(2);
            let cols = rect.width.saturating_sub(2).max(4);
            self.runtime
                .resize_pane(pane_id, rows, cols)
                .with_context(|| format!("Failed resizing pane {pane_id}"))?;
            if let Some(pane) = self.find_pane_mut(pane_id) {
                pane.buffer.resize(rows, cols);
            }
        }
        Ok(())
    }

    fn active_pane_id(&self) -> Option<PaneId> {
        self.active_session().ok().map(|s| s.focused_pane)
    }

    fn pane_at(&self, x: u16, y: u16) -> Option<PaneId> {
        self.pane_rects.iter().find_map(|(&pane_id, rect)| {
            let within_x = x >= rect.x && x < rect.x.saturating_add(rect.width);
            let within_y = y >= rect.y && y < rect.y.saturating_add(rect.height);
            if within_x && within_y {
                Some(pane_id)
            } else {
                None
            }
        })
    }

    fn pane_size_for_spawn(&self, pane_id: PaneId) -> (u16, u16) {
        let Some(rect) = self.pane_rects.get(&pane_id) else {
            return (24, 80);
        };
        (
            rect.height.saturating_sub(2).max(2),
            rect.width.saturating_sub(2).max(4),
        )
    }

    fn find_pane_mut(&mut self, pane_id: PaneId) -> Option<&mut PaneState> {
        for session in &mut self.sessions {
            if let Some(pane) = session.panes.get_mut(&pane_id) {
                return Some(pane);
            }
        }
        None
    }

    fn active_session(&self) -> Result<&SessionState> {
        self.sessions
            .get(self.active_session_idx)
            .ok_or_else(|| anyhow!("Active session index out of bounds"))
    }

    fn active_session_mut(&mut self) -> Result<&mut SessionState> {
        self.sessions
            .get_mut(self.active_session_idx)
            .ok_or_else(|| anyhow!("Active session index out of bounds"))
    }

    fn scroll_focused_pane_up(&mut self, lines: usize) -> Result<usize> {
        let pane_id = self
            .active_pane_id()
            .ok_or_else(|| anyhow!("No focused pane"))?;
        self.scroll_pane_up(pane_id, lines)
    }

    fn scroll_focused_pane_down(&mut self, lines: usize) -> Result<usize> {
        let pane_id = self
            .active_pane_id()
            .ok_or_else(|| anyhow!("No focused pane"))?;
        self.scroll_pane_down(pane_id, lines)
    }

    fn scroll_pane_up(&mut self, pane_id: PaneId, lines: usize) -> Result<usize> {
        let pane = self
            .active_session_mut()?
            .panes
            .get_mut(&pane_id)
            .ok_or_else(|| anyhow!("Pane {pane_id} not found"))?;
        pane.buffer.scroll_up(lines);
        Ok(pane.buffer.scroll_offset())
    }

    fn scroll_pane_down(&mut self, pane_id: PaneId, lines: usize) -> Result<usize> {
        let pane = self
            .active_session_mut()?
            .panes
            .get_mut(&pane_id)
            .ok_or_else(|| anyhow!("Pane {pane_id} not found"))?;
        pane.buffer.scroll_down(lines);
        Ok(pane.buffer.scroll_offset())
    }

    fn allocate_pane_id(&mut self) -> PaneId {
        let id = self.next_pane_id;
        self.next_pane_id += 1;
        id
    }

    fn allocate_session_id(&mut self) -> SessionId {
        let id = self.next_session_id;
        self.next_session_id += 1;
        id
    }
}

fn render_pane(
    frame: &mut ratatui::Frame,
    rect: Rect,
    pane: &PaneState,
    focused: bool,
    pane_number: usize,
) {
    let scroll_offset = pane.buffer.scroll_offset();
    let title = if focused {
        if scroll_offset == 0 {
            format!("* {} {}", pane.title, pane_number)
        } else {
            format!("* {} {} [+{}]", pane.title, pane_number, scroll_offset)
        }
    } else {
        if scroll_offset == 0 {
            format!("{} {}", pane.title, pane_number)
        } else {
            format!("{} {} [+{}]", pane.title, pane_number, scroll_offset)
        }
    };
    let border_style = if focused {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(border_style);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let text = pane.buffer.visible_text(inner.height as usize);
    let content = Paragraph::new(text).wrap(Wrap { trim: false });
    frame.render_widget(content, inner);
}

fn key_event_to_bytes(key: KeyEvent) -> Vec<u8> {
    match key.code {
        KeyCode::Char(c) => {
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                let lowered = c.to_ascii_lowercase() as u8;
                if lowered.is_ascii_lowercase() {
                    return vec![lowered - b'a' + 1];
                }
            }
            c.to_string().into_bytes()
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Left => b"\x1b[D".to_vec(),
        KeyCode::Right => b"\x1b[C".to_vec(),
        KeyCode::Up => b"\x1b[A".to_vec(),
        KeyCode::Down => b"\x1b[B".to_vec(),
        KeyCode::Home => b"\x1b[H".to_vec(),
        KeyCode::End => b"\x1b[F".to_vec(),
        KeyCode::Delete => b"\x1b[3~".to_vec(),
        KeyCode::Insert => b"\x1b[2~".to_vec(),
        KeyCode::PageUp => b"\x1b[5~".to_vec(),
        KeyCode::PageDown => b"\x1b[6~".to_vec(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::key_event_to_bytes;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn backspace_default_maps_to_del_byte() {
        let key = KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(key_event_to_bytes(key), vec![0x7f]);
    }

    #[test]
    fn enter_maps_to_carriage_return() {
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(key_event_to_bytes(key), vec![b'\r']);
    }

    #[test]
    fn ctrl_letter_maps_to_control_byte() {
        let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(key_event_to_bytes(key), vec![3]);
    }

    #[test]
    fn arrow_keys_map_to_ansi_sequences() {
        assert_eq!(
            key_event_to_bytes(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
            b"\x1b[D".to_vec()
        );
        assert_eq!(
            key_event_to_bytes(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)),
            b"\x1b[C".to_vec()
        );
        assert_eq!(
            key_event_to_bytes(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            b"\x1b[A".to_vec()
        );
        assert_eq!(
            key_event_to_bytes(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
            b"\x1b[B".to_vec()
        );
    }

    #[test]
    fn unsupported_key_maps_to_empty_bytes() {
        let key = KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE);
        assert!(key_event_to_bytes(key).is_empty());
    }
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode().context("Failed to enable raw mode")?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture)
        .context("Failed entering alternate screen")?;
    let backend = CrosstermBackend::new(out);
    Terminal::new(backend).context("Failed to initialize terminal")
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode().context("Failed to disable raw mode")?;
    execute!(stdout(), LeaveAlternateScreen, DisableMouseCapture)
        .context("Failed leaving alternate screen")?;
    Ok(())
}
