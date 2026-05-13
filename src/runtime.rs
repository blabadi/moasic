use std::{
    collections::HashMap,
    io::{Read, Write},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use anyhow::{Context, Result};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::layout::PaneId;

#[derive(Debug)]
pub enum RuntimeEvent {
    PaneOutput { pane_id: PaneId, data: Vec<u8> },
    PaneExited { pane_id: PaneId },
}

struct PaneProcess {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send>,
    erase_byte: u8,
}

pub struct PtyRuntime {
    panes: HashMap<PaneId, PaneProcess>,
    tx: Sender<RuntimeEvent>,
    rx: Receiver<RuntimeEvent>,
}

impl PtyRuntime {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            panes: HashMap::new(),
            tx,
            rx,
        }
    }

    pub fn spawn_pane(&mut self, pane_id: PaneId, shell: &str, rows: u16, cols: u16) -> Result<()> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(2),
                cols: cols.max(4),
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("Failed to open PTY")?;

        let cmd = CommandBuilder::new(shell);
        let child = pair
            .slave
            .spawn_command(cmd)
            .with_context(|| format!("Failed to spawn shell process: {shell}"))?;

        let master = pair.master;
        let erase_byte = detect_erase_byte(master.as_ref());
        let mut reader = master
            .try_clone_reader()
            .context("Failed to clone PTY reader")?;
        let writer = master.take_writer().context("Failed to get PTY writer")?;

        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        let data = buffer[..n].to_vec();
                        if tx.send(RuntimeEvent::PaneOutput { pane_id, data }).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = tx.send(RuntimeEvent::PaneExited { pane_id });
        });

        self.panes.insert(
            pane_id,
            PaneProcess {
                master,
                writer,
                child,
                erase_byte,
            },
        );
        Ok(())
    }

    pub fn resize_pane(&mut self, pane_id: PaneId, rows: u16, cols: u16) -> Result<()> {
        if let Some(process) = self.panes.get_mut(&pane_id) {
            process.master.resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(4),
                pixel_width: 0,
                pixel_height: 0,
            })?;
        }
        Ok(())
    }

    pub fn write_to_pane(&mut self, pane_id: PaneId, bytes: &[u8]) -> Result<()> {
        if let Some(process) = self.panes.get_mut(&pane_id) {
            process.writer.write_all(bytes)?;
            process.writer.flush()?;
        }
        Ok(())
    }

    pub fn kill_pane(&mut self, pane_id: PaneId) -> Result<()> {
        if let Some(mut process) = self.panes.remove(&pane_id) {
            process.child.kill()?;
        }
        Ok(())
    }

    pub fn drain_events(&self) -> Vec<RuntimeEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn erase_byte_for_pane(&self, pane_id: PaneId) -> u8 {
        self.panes
            .get(&pane_id)
            .map(|pane| pane.erase_byte)
            .unwrap_or(0x7f)
    }
}

impl Drop for PtyRuntime {
    fn drop(&mut self) {
        for (_, mut process) in self.panes.drain() {
            let _ = process.child.kill();
        }
    }
}

#[cfg(unix)]
fn detect_erase_byte(master: &dyn MasterPty) -> u8 {
    let Some(termios) = master.get_termios() else {
        return 0x7f;
    };
    let idx = libc::VERASE;
    if idx < termios.control_chars.len() {
        let value = termios.control_chars[idx] as u8;
        if value != 0 {
            return value;
        }
    }
    0x7f
}

#[cfg(not(unix))]
fn detect_erase_byte(_master: &dyn MasterPty) -> u8 {
    0x7f
}

#[cfg(test)]
mod tests {
    use super::PtyRuntime;

    #[test]
    fn missing_pane_uses_default_erase_byte() {
        let runtime = PtyRuntime::new();
        assert_eq!(runtime.erase_byte_for_pane(999), 0x7f);
    }

    #[test]
    fn missing_pane_operations_are_noop_successes() {
        let mut runtime = PtyRuntime::new();
        runtime
            .resize_pane(1, 24, 80)
            .expect("resize on missing pane should be ok");
        runtime
            .write_to_pane(1, b"hello")
            .expect("write on missing pane should be ok");
        runtime
            .kill_pane(1)
            .expect("kill on missing pane should be ok");
    }
}
