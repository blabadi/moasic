use std::collections::HashMap;

use crate::layout::{PaneId, PaneNode, SplitAxis};

pub type SessionId = u32;

pub struct PaneBuffer {
    parser: vt100::Parser,
    rows: u16,
    cols: u16,
}

impl std::fmt::Debug for PaneBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaneBuffer")
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .finish()
    }
}

impl PaneBuffer {
    pub fn new(scrollback_len: usize) -> Self {
        let rows = 24;
        let cols = 80;
        Self {
            parser: vt100::Parser::new(rows, cols, scrollback_len),
            rows,
            cols,
        }
    }

    pub fn append_bytes(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(2);
        let cols = cols.max(4);
        if self.rows == rows && self.cols == cols {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        self.parser.screen_mut().set_size(rows, cols);
    }

    pub fn scroll_up(&mut self, lines: usize) {
        let current = self.parser.screen().scrollback();
        self.parser.screen_mut().set_scrollback(current + lines);
    }

    pub fn scroll_down(&mut self, lines: usize) {
        let current = self.parser.screen().scrollback();
        self.parser
            .screen_mut()
            .set_scrollback(current.saturating_sub(lines));
    }

    pub fn reset_scrollback(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    pub fn scroll_offset(&self) -> usize {
        self.parser.screen().scrollback()
    }

    pub fn visible_text(&self, max_rows: usize) -> String {
        if max_rows == 0 {
            return String::new();
        }
        let (_, cols) = self.parser.screen().size();
        let mut rows = self
            .parser
            .screen()
            .rows(0, cols)
            .map(|row| row.trim_end().to_string())
            .collect::<Vec<_>>();
        if rows.len() > max_rows {
            rows.truncate(max_rows);
        }
        rows.join("\n")
    }
}

#[derive(Debug)]
pub struct PaneState {
    pub title: String,
    pub buffer: PaneBuffer,
}

impl PaneState {
    pub fn new() -> Self {
        Self {
            title: "Pane".to_string(),
            buffer: PaneBuffer::new(1000),
        }
    }
}

#[derive(Debug)]
pub struct SessionState {
    pub id: SessionId,
    pub name: String,
    pub layout: PaneNode,
    pub focused_pane: PaneId,
    pub panes: HashMap<PaneId, PaneState>,
}

impl SessionState {
    pub fn new(id: SessionId, name: String, first_pane: PaneId) -> Self {
        let mut panes = HashMap::new();
        panes.insert(first_pane, PaneState::new());

        Self {
            id,
            name,
            layout: PaneNode::Leaf(first_pane),
            focused_pane: first_pane,
            panes,
        }
    }

    pub fn split_focused(&mut self, axis: SplitAxis, new_pane: PaneId) -> Result<(), String> {
        if self.panes.contains_key(&new_pane) {
            return Err(format!("Pane {new_pane} already exists"));
        }
        if !self.layout.split_leaf(self.focused_pane, axis, new_pane) {
            return Err("Focused pane no longer exists".to_string());
        }
        self.panes.insert(new_pane, PaneState::new());
        self.focused_pane = new_pane;
        Ok(())
    }

    pub fn close_focused(&mut self) -> Result<PaneId, String> {
        if self.panes.len() == 1 {
            return Err("Cannot close the last pane in a session".to_string());
        }

        let target = self.focused_pane;
        if !self.layout.remove_leaf(target) {
            return Err("Failed to remove focused pane from layout".to_string());
        }
        self.panes.remove(&target);
        self.focused_pane = self.layout.first_leaf_id();
        Ok(target)
    }

    pub fn focus_next(&mut self) {
        let leafs = self.layout.leaf_ids();
        if leafs.is_empty() {
            return;
        }
        if let Some(current_idx) = leafs.iter().position(|id| *id == self.focused_pane) {
            let next_idx = (current_idx + 1) % leafs.len();
            self.focused_pane = leafs[next_idx];
        } else {
            self.focused_pane = leafs[0];
        }
    }

    pub fn focus_pane_number(&mut self, pane_number: usize) -> Result<PaneId, String> {
        if pane_number == 0 {
            return Err("Pane number must be >= 1".to_string());
        }
        let leafs = self.layout.leaf_ids();
        if pane_number > leafs.len() {
            return Err(format!(
                "Pane {pane_number} does not exist (visible panes: {})",
                leafs.len()
            ));
        }
        let pane_id = leafs[pane_number - 1];
        self.focused_pane = pane_id;
        Ok(pane_id)
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneBuffer, SessionState};
    use crate::layout::SplitAxis;

    #[test]
    fn session_split_and_focus_cycle() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        session
            .split_focused(SplitAxis::Vertical, 11)
            .expect("split should work");
        assert_eq!(session.focused_pane, 11);

        session.focus_next();
        assert_eq!(session.focused_pane, 10);
    }

    #[test]
    fn cannot_close_last_pane() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        let err = session
            .close_focused()
            .expect_err("closing last pane should fail");
        assert!(err.contains("last pane"));
    }

    #[test]
    fn pane_buffer_ignores_ansi_but_keeps_text() {
        let mut buffer = PaneBuffer::new(10);
        buffer.append_bytes(b"\x1b[32mgreen\x1b[0m");
        assert_eq!(buffer.visible_text(1).trim_end(), "green");
    }

    #[test]
    fn pane_buffer_keeps_command_line_on_crlf() {
        let mut buffer = PaneBuffer::new(10);
        buffer.append_bytes(b"echo hi\r\n");
        assert!(buffer.visible_text(2).contains("echo hi"));
    }

    #[test]
    fn pane_buffer_overwrites_line_after_carriage_return() {
        let mut buffer = PaneBuffer::new(10);
        buffer.append_bytes(b"abcdef\rxy");
        assert_eq!(buffer.visible_text(1).trim_end(), "xycdef");
    }

    #[test]
    fn pane_buffer_handles_line_erase_escape() {
        let mut buffer = PaneBuffer::new(10);
        buffer.append_bytes(b"abcdef\r\x1b[Kxy");
        assert_eq!(buffer.visible_text(1).trim_end(), "xy");
    }

    #[test]
    fn focus_pane_number_uses_visible_order() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        session
            .split_focused(SplitAxis::Vertical, 11)
            .expect("split should work");
        session
            .split_focused(SplitAxis::Horizontal, 12)
            .expect("split should work");
        session.focus_pane_number(2).expect("pane 2 should exist");
        assert_eq!(session.focused_pane, session.layout.leaf_ids()[1]);
    }

    #[test]
    fn split_focused_rejects_duplicate_pane_id() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        let err = session
            .split_focused(SplitAxis::Vertical, 10)
            .expect_err("duplicate pane id should fail");
        assert!(err.contains("already exists"));
    }

    #[test]
    fn focus_next_falls_back_to_first_leaf_when_focus_is_missing() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        session
            .split_focused(SplitAxis::Vertical, 11)
            .expect("split should work");
        session.focused_pane = 999;
        session.focus_next();
        assert_eq!(session.focused_pane, session.layout.leaf_ids()[0]);
    }

    #[test]
    fn focus_pane_number_validates_bounds() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        assert!(
            session
                .focus_pane_number(0)
                .expect_err("pane number zero should fail")
                .contains(">= 1")
        );
        assert!(
            session
                .focus_pane_number(2)
                .expect_err("out of range pane should fail")
                .contains("does not exist")
        );
    }

    #[test]
    fn close_focused_updates_focus_to_first_leaf() {
        let mut session = SessionState::new(1, "s".to_string(), 10);
        session
            .split_focused(SplitAxis::Vertical, 11)
            .expect("split should work");
        assert_eq!(session.focused_pane, 11);
        let removed = session.close_focused().expect("close should work");
        assert_eq!(removed, 11);
        assert_eq!(session.focused_pane, 10);
    }

    #[test]
    fn pane_buffer_resize_applies_minimum_dimensions() {
        let mut buffer = PaneBuffer::new(10);
        buffer.resize(0, 0);
        let summary = format!("{buffer:?}");
        assert!(summary.contains("rows: 2"));
        assert!(summary.contains("cols: 4"));
    }

    #[test]
    fn pane_buffer_visible_text_with_zero_rows_is_empty() {
        let mut buffer = PaneBuffer::new(10);
        buffer.append_bytes(b"hello");
        assert_eq!(buffer.visible_text(0), "");
    }

    #[test]
    fn pane_buffer_scrollback_moves_with_bounds() {
        let mut buffer = PaneBuffer::new(200);
        for i in 0..80 {
            buffer.append_bytes(format!("line-{i}\r\n").as_bytes());
        }
        buffer.scroll_up(1000);
        assert!(buffer.scroll_offset() > 0);
        buffer.scroll_down(1000);
        assert_eq!(buffer.scroll_offset(), 0);
    }
}
