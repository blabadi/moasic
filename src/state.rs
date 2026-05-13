use std::{env, fs, path::PathBuf};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

use crate::{layout::PaneNode, model::SessionId};

#[derive(Debug, Serialize, Deserialize)]
pub struct PersistedWorkspace {
    pub active_session_id: SessionId,
    pub sessions: Vec<PersistedSession>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PersistedSession {
    pub id: SessionId,
    pub name: String,
    pub focused_pane: u32,
    pub layout: PaneNode,
}

pub enum LoadOutcome {
    Missing,
    Loaded(PersistedWorkspace),
    Invalid(String),
}

pub fn load_workspace() -> Result<LoadOutcome> {
    let path = state_file_path()?;
    let legacy_path = legacy_state_file_path()?;
    let load_path = if path.exists() {
        path
    } else if legacy_path.exists() {
        legacy_path
    } else {
        return Ok(LoadOutcome::Missing);
    };

    let content = fs::read_to_string(&load_path)
        .with_context(|| format!("Failed to read state file at {}", load_path.display()))?;
    match serde_json::from_str::<PersistedWorkspace>(&content) {
        Ok(workspace) => Ok(LoadOutcome::Loaded(workspace)),
        Err(err) => Ok(LoadOutcome::Invalid(format!(
            "Invalid state file ({}): {err}",
            load_path.display()
        ))),
    }
}

pub fn save_workspace(workspace: &PersistedWorkspace) -> Result<()> {
    let path = state_file_path()?;
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("State path has no parent: {}", path.display()))?;
    fs::create_dir_all(parent)
        .with_context(|| format!("Failed to create state directory {}", parent.display()))?;
    let json = serde_json::to_string_pretty(workspace).context("Failed to serialize workspace")?;
    fs::write(&path, json).with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(())
}

fn state_file_path() -> Result<PathBuf> {
    let config_dir = if let Ok(path) = env::var("XDG_CONFIG_HOME") {
        PathBuf::from(path)
    } else {
        let home = env::var("HOME").context("HOME is not set")?;
        PathBuf::from(home).join(".config")
    };
    Ok(config_dir.join("moasic").join("state.json"))
}

fn legacy_state_file_path() -> Result<PathBuf> {
    let config_dir = if let Ok(path) = env::var("XDG_CONFIG_HOME") {
        PathBuf::from(path)
    } else {
        let home = env::var("HOME").context("HOME is not set")?;
        PathBuf::from(home).join(".config")
    };
    Ok(config_dir.join("tmux-terminal").join("state.json"))
}
