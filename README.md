# moasic

A minimal Rust terminal UI with built-in pane and session management (tmux-like behavior without memorizing tmux key chords).

## Current capabilities

- Multiple panes in one terminal window
- Multiple sessions with quick switching
- One shell process per pane via PTY
- Command mode with short commands
- Workspace/session layout persistence across restarts

## Run locally

```bash
source ~/.cargo/env
cargo run
```

## Build

```bash
source ~/.cargo/env
cargo build --release
```

Binary path:

`target/release/moasic`

## Install locally (Linux)

```bash
source ~/.cargo/env
cargo install --path .
```

Then run:

```bash
moasic
```

## Controls

- `Ctrl+g` -> enter command mode
- `Ctrl+q` -> quit app
- Mouse wheel on a pane -> scroll pane output up/down
- `Shift+PageUp` / `Shift+PageDown` -> scroll focused pane output

### Command mode

- `vsplit` : split focused pane vertically
- `hsplit` : split focused pane horizontally
- `close` : close focused pane
- `next` : focus next pane
- `<number>` : focus pane by on-screen number (example: `3`)
- `new` : create new session
- `snext` : switch to next session
- `sprev` : switch to previous session
- `rename <name>` : rename active session
- `q` : quit

## Minimal UI wireframes

### 1. Single session with one pane

```text
+-------------------------------------------+
| * Pane 1 (1)                              |
|                                           |
| $                                         |
+-------------------------------------------+
| [*1:session-1*] | status...               |
+-------------------------------------------+
```

### 2. Two-pane split

```text
+----------------------+--------------------+
| * Pane 1 (1)         | Pane 2 (2)         |
|                      |                    |
| $                    | $                  |
+----------------------+--------------------+
| [*1:dev*] [2:ops] | status...             |
+-------------------------------------------+
```

### 3. Command input visible

```text
+-------------------------------------------+
| panes area                                |
+-------------------------------------------+
| [*1:dev*] [2:ops] | Commands: ...         |
+-------------------------------------------+
| Command> next                              |
+-------------------------------------------+
```

## Troubleshooting

- If behavior seems outdated, restart with a fresh run (`cargo run`) to ensure the newest binary is active.
- State file path: `~/.config/moasic/state.json` (legacy `~/.config/tmux-terminal/state.json` is still read)
