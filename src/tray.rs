//! System tray state, procedural status icons, and menu model for `sortify`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tray_icon::TrayIconBuilder;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};

use crate::config::Config;
use crate::error::{Result, SortifyError};
use crate::journal::Journal;
use crate::watcher::DirWatcher;

/// Shared pause state synchronized between the tray thread and the watcher loop.
#[allow(dead_code)]
#[derive(Debug)]
pub struct TrayState {
    paused: Arc<AtomicBool>,
}

#[allow(dead_code)]
impl TrayState {
    /// Creates a new [`TrayState`] with the given initial `paused` flag.
    pub fn new(paused: bool) -> Self {
        Self {
            paused: Arc::new(AtomicBool::new(paused)),
        }
    }

    /// Returns `true` if sorting is currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Sets the paused state explicitly.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    /// Atomically toggles the paused state and returns the new value.
    pub fn toggle_paused(&self) -> bool {
        let prev = self.paused.fetch_xor(true, Ordering::SeqCst);
        !prev
    }

    /// Clones the underlying [`Arc`] handle for sharing across threads.
    pub fn clone_handle(&self) -> Self {
        Self {
            paused: Arc::clone(&self.paused),
        }
    }
}

/// Actions triggered from the system tray context menu.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMenuAction {
    TogglePause,
    UndoLast,
    Quit,
}

#[allow(dead_code)]
pub const MENU_ID_TOGGLE_PAUSE: &str = "toggle_pause";
#[allow(dead_code)]
pub const MENU_ID_UNDO_LAST: &str = "undo_last";
#[allow(dead_code)]
pub const MENU_ID_QUIT: &str = "quit";

/// Parses a tray menu item ID into a [`TrayMenuAction`].
#[allow(dead_code)]
pub fn parse_menu_action(id: &str) -> Option<TrayMenuAction> {
    match id {
        MENU_ID_TOGGLE_PAUSE => Some(TrayMenuAction::TogglePause),
        MENU_ID_UNDO_LAST => Some(TrayMenuAction::UndoLast),
        MENU_ID_QUIT => Some(TrayMenuAction::Quit),
        _ => None,
    }
}

/// Returns the menu label for the pause/resume toggle item.
#[allow(dead_code)]
pub fn pause_label(paused: bool) -> &'static str {
    if paused {
        "Resume Sorting"
    } else {
        "Pause Sorting"
    }
}

/// Returns the tray icon tooltip text for the current state.
#[allow(dead_code)]
pub fn tray_tooltip(paused: bool) -> &'static str {
    if paused {
        "Sortify — Paused"
    } else {
        "Sortify — Active"
    }
}

/// Generates a square `size x size` RGBA icon buffer representing active (green) or paused (amber).
#[allow(dead_code)]
pub fn build_icon_rgba(paused: bool, size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let (r, g, b) = if paused {
        (245u8, 158u8, 11u8)
    } else {
        (34u8, 197u8, 94u8)
    };

    let center = (size as f32 - 1.0) / 2.0;
    let radius = (size as f32) * 0.42;
    let radius_sq = radius * radius;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            if dx * dx + dy * dy <= radius_sq {
                let idx = ((y * size + x) * 4) as usize;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    rgba
}

/// Builds a 32x32 [`tray_icon::Icon`] for the active or paused state.
#[allow(dead_code)]
pub fn build_status_icon(paused: bool) -> Result<tray_icon::Icon> {
    let size = 32;
    let rgba = build_icon_rgba(paused, size);
    tray_icon::Icon::from_rgba(rgba, size, size)
        .map_err(|err| SortifyError::Other(format!("failed to build tray icon: {err}")))
}

/// Configuration for running `sortify` in system tray mode.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct TrayRunConfig {
    /// Loaded and validated `sortify` configuration.
    pub config: Config,

    /// Path to the JSONL operation journal.
    pub journal_path: PathBuf,

    /// When `true`, simulates file moves without modifying the filesystem or journal.
    pub dry_run: bool,

    /// Debounce duration in milliseconds for directory watching.
    pub debounce_ms: u64,
}

#[cfg(windows)]
#[allow(dead_code)]
fn pump_windows_messages() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };

    // SAFETY: Standard Win32 non-blocking message pump for the current thread's tray window.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
fn pump_windows_messages() {}

/// Runs the system tray icon event loop alongside a background [`DirWatcher`] thread.
#[allow(dead_code)]
pub fn run_tray<F>(run_config: TrayRunConfig, on_candidate: F) -> Result<()>
where
    F: Fn(&Path, &Config, &Journal, bool) -> Result<()> + Send + 'static,
{
    let state = TrayState::new(false);
    let shutdown = Arc::new(AtomicBool::new(false));

    let dir_watcher = DirWatcher::start(
        &run_config.config.watch_dirs,
        Duration::from_millis(run_config.debounce_ms),
    )?;

    let worker_state = state.clone_handle();
    let worker_shutdown = Arc::clone(&shutdown);
    let worker_config = run_config.config.clone();
    let worker_journal_path = run_config.journal_path.clone();
    let worker_dry_run = run_config.dry_run;

    let worker_handle = std::thread::spawn(move || {
        let journal = Journal::new(&worker_journal_path);
        while !worker_shutdown.load(Ordering::Relaxed) {
            match dir_watcher
                .next_candidates(Duration::from_millis(300), &worker_config.ignore_extensions)
            {
                Ok(candidates) => {
                    if worker_state.is_paused() {
                        continue;
                    }
                    for path in candidates {
                        if let Err(err) =
                            on_candidate(&path, &worker_config, &journal, worker_dry_run)
                        {
                            tracing::error!(
                                file = %path.display(),
                                error = %err,
                                "failed to process file"
                            );
                        }
                    }
                }
                Err(err) => {
                    tracing::error!(error = %err, "watcher error");
                }
            }
        }
    });

    let menu = Menu::new();
    let toggle_item = MenuItem::with_id(MENU_ID_TOGGLE_PAUSE, pause_label(false), true, None);
    let undo_item = MenuItem::with_id(MENU_ID_UNDO_LAST, "Undo Last Move", true, None);
    let separator = PredefinedMenuItem::separator();
    let quit_item = MenuItem::with_id(MENU_ID_QUIT, "Quit", true, None);

    menu.append_items(&[&toggle_item, &undo_item, &separator, &quit_item])
        .map_err(|err| SortifyError::Other(format!("failed to build tray menu: {err}")))?;

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tray_tooltip(false))
        .with_icon(build_status_icon(false)?)
        .build()
        .map_err(|err| SortifyError::Other(format!("failed to create tray icon: {err}")))?;

    tracing::info!(
        watch_dirs = run_config.config.watch_dirs.len(),
        debounce_ms = run_config.debounce_ms,
        dry_run = run_config.dry_run,
        "system tray started"
    );

    let main_journal = Journal::new(&run_config.journal_path);
    let menu_rx = MenuEvent::receiver();

    'event_loop: loop {
        pump_windows_messages();

        while let Ok(event) = menu_rx.try_recv() {
            match parse_menu_action(event.id().as_ref()) {
                Some(TrayMenuAction::TogglePause) => {
                    let paused = state.toggle_paused();
                    toggle_item.set_text(pause_label(paused));
                    if let Err(err) = tray_icon.set_icon(Some(build_status_icon(paused)?)) {
                        tracing::error!(error = %err, "failed to update tray icon");
                    }
                    if let Err(err) = tray_icon.set_tooltip(Some(tray_tooltip(paused))) {
                        tracing::error!(error = %err, "failed to update tray tooltip");
                    }
                    tracing::info!(paused, "toggled sorting pause state");
                }
                Some(TrayMenuAction::UndoLast) => match main_journal.undo_latest() {
                    Ok(Some(record)) => {
                        tracing::info!(
                            from = %record.entry.destination.display(),
                            to = %record.restored_to.display(),
                            rule = %record.entry.rule_name,
                            "undid last move from tray"
                        );
                    }
                    Ok(None) => {
                        tracing::info!("no operations to undo");
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "failed to undo last move from tray");
                    }
                },
                Some(TrayMenuAction::Quit) => {
                    tracing::info!("shutting down system tray");
                    shutdown.store(true, Ordering::Relaxed);
                    break 'event_loop;
                }
                None => {}
            }
        }

        std::thread::sleep(Duration::from_millis(50));
    }

    let _ = worker_handle.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{
        MENU_ID_QUIT, MENU_ID_TOGGLE_PAUSE, MENU_ID_UNDO_LAST, TrayMenuAction, TrayRunConfig,
        TrayState, build_icon_rgba, build_status_icon, parse_menu_action, pause_label,
        tray_tooltip,
    };
    use crate::config::{Config, Rule};

    #[test]
    fn tray_state_toggles_and_shares_across_handles() {
        let state = TrayState::new(false);
        let worker_handle = state.clone_handle();

        assert!(!state.is_paused());
        assert!(!worker_handle.is_paused());

        assert!(state.toggle_paused());
        assert!(state.is_paused());
        assert!(worker_handle.is_paused());

        assert!(!worker_handle.toggle_paused());
        assert!(!state.is_paused());

        state.set_paused(true);
        assert!(worker_handle.is_paused());
    }

    #[test]
    fn parse_menu_action_maps_known_ids_and_rejects_unknown() {
        assert_eq!(
            parse_menu_action(MENU_ID_TOGGLE_PAUSE),
            Some(TrayMenuAction::TogglePause)
        );
        assert_eq!(
            parse_menu_action(MENU_ID_UNDO_LAST),
            Some(TrayMenuAction::UndoLast)
        );
        assert_eq!(parse_menu_action(MENU_ID_QUIT), Some(TrayMenuAction::Quit));
        assert_eq!(parse_menu_action("unknown_id"), None);
    }

    #[test]
    fn labels_and_tooltips_reflect_pause_state() {
        assert_eq!(pause_label(false), "Pause Sorting");
        assert_eq!(pause_label(true), "Resume Sorting");

        assert_eq!(tray_tooltip(false), "Sortify — Active");
        assert_eq!(tray_tooltip(true), "Sortify — Paused");
    }

    #[test]
    fn build_icon_rgba_has_expected_length_and_distinct_colors() {
        let active = build_icon_rgba(false, 32);
        let paused = build_icon_rgba(true, 32);

        assert_eq!(active.len(), 32 * 32 * 4);
        assert_eq!(paused.len(), 32 * 32 * 4);
        assert_ne!(active, paused);
    }

    #[test]
    fn build_status_icon_succeeds_for_both_states() {
        assert!(build_status_icon(false).is_ok());
        assert!(build_status_icon(true).is_ok());
    }

    #[test]
    fn tray_run_config_and_shutdown_signal_work_across_threads() {
        let config = Config {
            watch_dirs: vec![PathBuf::from("D:/Inbox")],
            ignore_extensions: vec!["tmp".to_string()],
            duplicates_dir: None,
            rules: vec![Rule {
                name: "docs".to_string(),
                destination: PathBuf::from("D:/Docs"),
                extensions: vec!["pdf".to_string()],
                keywords: vec![],
                min_size_bytes: None,
                max_size_bytes: None,
            }],
        };
        let run_config = TrayRunConfig {
            config,
            journal_path: PathBuf::from("sortify-journal.jsonl"),
            dry_run: true,
            debounce_ms: 500,
        };
        assert!(run_config.dry_run);
        assert_eq!(run_config.debounce_ms, 500);

        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = Arc::clone(&shutdown);
        let handle = std::thread::spawn(move || {
            while !worker_shutdown.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
            true
        });

        shutdown.store(true, Ordering::Relaxed);
        assert!(handle.join().expect("worker thread should join cleanly"));
    }
}
