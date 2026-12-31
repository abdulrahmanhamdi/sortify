//! System tray state, procedural status icons, and menu model for `sortify`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Result, SortifyError};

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

#[cfg(test)]
mod tests {
    use super::{
        MENU_ID_QUIT, MENU_ID_TOGGLE_PAUSE, MENU_ID_UNDO_LAST, TrayMenuAction, TrayState,
        build_icon_rgba, build_status_icon, parse_menu_action, pause_label, tray_tooltip,
    };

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
}
