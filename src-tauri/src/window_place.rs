//! The main window opens where it was last left (batch 5, Ticket 05): its size
//! and place are followed as the person moves and resizes it, written when the
//! window closes or hides and when Tasknotes quits, and put back at launch.
//!
//! Full screen is never restored: while the window is in full screen (or in the
//! Dock) its frame is not followed, so the place kept is the last ordinary one.
//! A saved place that no connected screen shows, or one smaller than the
//! window's minimum, is ignored and the window opens centred at its default size.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, Monitor, Runtime, WebviewWindow, Window,
    WindowEvent,
};

/// The file name inside the app data folder, beside the shell settings.
pub const PLACE_FILE: &str = "window-place.json";

const MAIN_WINDOW: &str = "main";

/// How much of the title bar must lie on a screen for a saved place to count:
/// enough to see the window and drag it.
const TITLE_BAR_HEIGHT: f64 = 28.0;
const GRAB_WIDTH: f64 = 80.0;

/// The window's outer top-left corner and inner size, in points. Points rather
/// than pixels so a place survives a move between screens of different density.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A connected screen's frame, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The saved place to restore, or `None` to keep the centred default: when the
/// place is smaller than the window's minimum, or no screen shows enough of its
/// title bar to see and drag it (the screen it was on is gone, or moved).
pub fn restorable(
    saved: Place,
    screens: &[Screen],
    min_width: f64,
    min_height: f64,
) -> Option<Place> {
    let finite = [saved.x, saved.y, saved.width, saved.height]
        .iter()
        .all(|value| value.is_finite());
    if !finite || saved.width < min_width || saved.height < min_height {
        return None;
    }
    let grab = GRAB_WIDTH.min(saved.width);
    let reachable = screens.iter().any(|screen| {
        let across = (saved.x + saved.width).min(screen.x + screen.width) - saved.x.max(screen.x);
        let down =
            (saved.y + TITLE_BAR_HEIGHT).min(screen.y + screen.height) - saved.y.max(screen.y);
        across >= grab && down > 0.0
    });
    reachable.then_some(saved)
}

/// A missing, unreadable or malformed file means there is no saved place.
pub fn load_place(path: &Path) -> Option<Place> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes beside the file and renames over it, so a crash never leaves half a file.
pub fn save_place(path: &Path, place: &Place) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("json.partial");
    let text = serde_json::to_string_pretty(place).map_err(std::io::Error::other)?;
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

/// The place followed during this launch and where it is written.
struct Followed {
    path: PathBuf,
    place: Mutex<Option<Place>>,
}

/// Puts the main window back where it was and starts following it.
pub fn start<R: Runtime>(app: &AppHandle<R>, data_dir: &Path) {
    let path = data_dir.join(PLACE_FILE);
    let window = app.get_webview_window(MAIN_WINDOW);
    if let (Some(window), Some(saved)) = (&window, load_place(&path)) {
        restore(app, window, saved);
    }
    let place = window
        .as_ref()
        .and_then(|window| current_place(&window.as_ref().window()));
    app.manage(Followed {
        path,
        place: Mutex::new(place),
    });
}

fn restore<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, saved: Place) {
    let (min_width, min_height) = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == MAIN_WINDOW)
        .map(|config| {
            (
                config.min_width.unwrap_or(0.0),
                config.min_height.unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));
    let screens: Vec<Screen> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(screen_of)
        .collect();
    if let Some(place) = restorable(saved, &screens, min_width, min_height) {
        let _ = window.set_size(LogicalSize::new(place.width, place.height));
        let _ = window.set_position(LogicalPosition::new(place.x, place.y));
    }
}

fn screen_of(monitor: &Monitor) -> Screen {
    let scale = monitor.scale_factor();
    let position = monitor.position().to_logical::<f64>(scale);
    let size = monitor.size().to_logical::<f64>(scale);
    Screen {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    }
}

/// The window's ordinary frame, or `None` while it is in full screen or in the
/// Dock, whose frames are never kept.
fn current_place<R: Runtime>(window: &Window<R>) -> Option<Place> {
    if window.is_fullscreen().unwrap_or(true) || window.is_minimized().unwrap_or(true) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(Place {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

/// Follows moves and resizes of the main window, and writes its place when it
/// closes or hides to the menu bar. Never handles the event for anyone else.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let Some(followed) = window.app_handle().try_state::<Followed>() else {
        return;
    };
    match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            if let Some(place) = current_place(window) {
                *followed.place.lock().unwrap_or_else(|e| e.into_inner()) = Some(place);
            }
        }
        WindowEvent::CloseRequested { .. } => {
            if let Some(place) = current_place(window) {
                *followed.place.lock().unwrap_or_else(|e| e.into_inner()) = Some(place);
            }
            write(&followed);
        }
        _ => {}
    }
}

/// As Tasknotes ends, however it quits, the last place is written.
pub fn save_on_quit<R: Runtime>(app: &AppHandle<R>) {
    if let Some(followed) = app.try_state::<Followed>() {
        write(&followed);
    }
}

fn write(followed: &Followed) {
    let place = *followed.place.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(place) = place {
        let _ = save_place(&followed.path, &place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: Screen = Screen {
        x: 0.0,
        y: 0.0,
        width: 1512.0,
        height: 982.0,
    };
    /// A second screen to the right of the laptop.
    const EXTERNAL: Screen = Screen {
        x: 1512.0,
        y: -200.0,
        width: 2560.0,
        height: 1440.0,
    };

    fn place(x: f64, y: f64, width: f64, height: f64) -> Place {
        Place {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_place_on_a_connected_screen_is_restored() {
        let saved = place(200.0, 120.0, 900.0, 640.0);
        assert_eq!(restorable(saved, &[LAPTOP], 760.0, 540.0), Some(saved));
    }

    #[test]
    fn a_place_on_the_second_screen_is_restored_while_it_is_connected() {
        let saved = place(2000.0, 100.0, 1200.0, 800.0);
        assert_eq!(
            restorable(saved, &[LAPTOP, EXTERNAL], 760.0, 540.0),
            Some(saved)
        );
        assert_eq!(restorable(saved, &[LAPTOP], 760.0, 540.0), None);
    }

    #[test]
    fn a_place_off_every_screen_falls_back_to_the_default() {
        for saved in [
            place(-3000.0, 100.0, 900.0, 640.0),
            place(200.0, 5000.0, 900.0, 640.0),
            place(200.0, -900.0, 900.0, 640.0),
        ] {
            assert_eq!(restorable(saved, &[LAPTOP, EXTERNAL], 760.0, 540.0), None);
        }
    }

    #[test]
    fn a_window_needs_enough_of_its_title_bar_on_a_screen() {
        // Only 40 points of its width remain on the laptop: too little to drag.
        let barely = place(1472.0, 100.0, 900.0, 640.0);
        assert_eq!(restorable(barely, &[LAPTOP], 760.0, 540.0), None);
        // Its title bar is above the screen even though its body is on it.
        let title_bar_off = place(200.0, -40.0, 900.0, 640.0);
        assert_eq!(restorable(title_bar_off, &[LAPTOP], 760.0, 540.0), None);
        // Partly off the right edge is still fine.
        let partly = place(1300.0, 100.0, 900.0, 640.0);
        assert_eq!(restorable(partly, &[LAPTOP], 760.0, 540.0), Some(partly));
    }

    #[test]
    fn a_place_smaller_than_the_minimum_falls_back_to_the_default() {
        assert_eq!(
            restorable(place(100.0, 100.0, 700.0, 640.0), &[LAPTOP], 760.0, 540.0),
            None
        );
        assert_eq!(
            restorable(place(100.0, 100.0, 900.0, 500.0), &[LAPTOP], 760.0, 540.0),
            None
        );
        let exact = place(100.0, 100.0, 760.0, 540.0);
        assert_eq!(restorable(exact, &[LAPTOP], 760.0, 540.0), Some(exact));
    }

    #[test]
    fn a_place_that_is_not_a_number_falls_back_to_the_default() {
        assert_eq!(
            restorable(
                place(f64::NAN, 100.0, 900.0, 640.0),
                &[LAPTOP],
                760.0,
                540.0
            ),
            None
        );
        assert_eq!(
            restorable(
                place(100.0, 100.0, f64::INFINITY, 640.0),
                &[LAPTOP],
                760.0,
                540.0
            ),
            None
        );
    }

    #[test]
    fn with_no_screen_reported_nothing_is_restored() {
        assert_eq!(
            restorable(place(100.0, 100.0, 900.0, 640.0), &[], 760.0, 540.0),
            None
        );
    }

    #[test]
    fn a_saved_place_reads_back_and_a_bad_file_reads_as_none() {
        let dir =
            std::env::temp_dir().join(format!("tasknotes-window-place-{}", std::process::id()));
        let path = dir.join(PLACE_FILE);
        assert_eq!(load_place(&path), None);
        let saved = place(321.5, 87.0, 1000.0, 700.0);
        save_place(&path, &saved).unwrap();
        assert_eq!(load_place(&path), Some(saved));
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(load_place(&path), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
