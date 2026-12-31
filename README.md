# sortify

A lightweight, reliable background file organizer written in Rust. `sortify` watches your target directories (such as `Downloads` or `Desktop`), classifies incoming files using declarative TOML rules, detects duplicates with streaming `blake3` hashing, and records every move in an append-only JSONL journal so you can undo operations safely.

## Features

- **Live Directory Watching:** Non-recursive debounced watching via `notify` that ignores incomplete downloads (`.tmp`, `.part`, `.crdownload`, `.download`).
- **Declarative TOML Rules:** Match files by extension, case-insensitive filename keywords, and size bounds (`min_size_bytes`, `max_size_bytes`), evaluated in priority order.
- **Streaming Duplicate Detection:** Compares file sizes first and computes `blake3` digests in 64 KiB chunks only when sizes match.
- **Safe File Transfers:** Auto-creates destination directories, resolves filename collisions (`report (1).pdf`), and falls back to copy-then-delete on cross-device moves.
- **Dry-Run Mode (`--dry-run`):** Preview every action without moving files or writing to the journal.
- **Persistent Journal & Undo:** Records moves in `sortify-journal.jsonl` and supports reversing the last `N` operations in reverse order.

## Build from Source

```bash
cargo build --release
```

The compiled binary is placed at:
- **Windows:** `target\release\sortify.exe`
- **Linux / macOS:** `target/release/sortify`

## Quick Configuration (`rules.toml`)

Copy the example configuration to `rules.toml` and customize it for your paths:

```bash
cp rules.example.toml rules.toml
```

Key configuration fields:
- `watch_dirs`: List of directories to monitor or scan.
- `ignore_extensions`: Extensions to skip (defaults to `["tmp", "part", "crdownload", "download"]`).
- `duplicates_dir`: Optional directory where duplicate files are moved. If omitted, duplicates are skipped and left in place.
- `[[rules]]`: Ordered list of classification rules (first match wins). Each rule supports `name`, `destination`, `extensions`, `keywords`, `min_size_bytes`, and `max_size_bytes`.

## CLI Usage

Global options available across subcommands:
- `-c, --config <PATH>`: Path to the TOML configuration file (default: `rules.toml`).
- `-j, --journal <PATH>`: Path to the JSONL operation journal (default: `sortify-journal.jsonl`).

### Subcommands

```bash
# Validate configuration
sortify check
sortify check --config rules.example.toml

# One-shot scan of existing files
sortify scan --dry-run
sortify scan

# Continuous background watching (headless CLI)
sortify run --dry-run --debounce-ms 500
sortify run

# Run in the system tray with background watching
sortify tray --dry-run --debounce-ms 500
sortify tray

# Undo recent move operations
sortify undo
sortify undo --count 3
```

### System Tray Mode (`sortify tray`)

`sortify tray` runs the directory watcher in the background with a system tray icon and context menu:
- **Pause Sorting / Resume Sorting:** Temporarily pauses or resumes file organization while updating the tray icon color (green when active, amber when paused).
- **Undo Last Move:** Immediately restores the most recent move recorded in the journal.
- **Quit:** Signals the background watcher to stop and exits cleanly.

### Logging

Control log verbosity using the `RUST_LOG` environment variable (defaults to `info`):

```bash
RUST_LOG=debug sortify scan --dry-run
```

## Running in the Background

### Windows (Task Scheduler)

1. Open **Task Scheduler** and choose **Create Task...**.
2. Under **General**, name the task `sortify` and select **Run only when user is logged on**.
3. Under **Triggers**, add **At log on** for your user.
4. Under **Actions**, choose **Start a program**:
   - **Program/script:** `C:\path\to\sortify.exe`
   - **Add arguments:** `run --config C:\path\to\rules.toml --journal C:\path\to\sortify-journal.jsonl`
     *(Use `tray` instead of `run` if you prefer a system tray icon with Pause/Resume and Undo controls.)*
   - **Start in:** `C:\path\to`
5. Save the task (you can also run it immediately from the Task Scheduler library).

### Linux (`systemd --user`)

Create `~/.config/systemd/user/sortify.service`:

```ini
[Unit]
Description=sortify background file organizer
After=default.target

[Service]
ExecStart=/usr/local/bin/sortify run --config %h/.config/sortify/rules.toml --journal %h/.local/share/sortify/sortify-journal.jsonl
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
```

Enable and start the service:

```bash
systemctl --user daemon-reload
systemctl --user enable --now sortify
```

### macOS (`launchd`)

Create `~/Library/LaunchAgents/com.sortify.agent.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.sortify.agent</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/sortify</string>
    <string>run</string>
    <string>--config</string>
    <string>/Users/YOUR_USER/.config/sortify/rules.toml</string>
    <string>--journal</string>
    <string>/Users/YOUR_USER/.local/share/sortify/sortify-journal.jsonl</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
</dict>
</plist>
```

Load the agent:

```bash
launchctl load ~/Library/LaunchAgents/com.sortify.agent.plist
```

## Development & Testing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
