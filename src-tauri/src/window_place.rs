//! The main window opens where it was last left (batch 5, Ticket 05): its size
//! and place are followed as the person moves and resizes it, written within a
//! second of a change, when the window closes or hides and when Tasknotes
//! quits, and put back at launch before the window first shows.
//!
//! Full screen is never restored: while the window is in full screen (or in the
//! Dock) its frame is not followed, so the place kept is the last ordinary one.
//! A saved place whose title bar no connected screen fully shows, or one
//! smaller than the window's minimum, is ignored and the window opens centred
//! at its default size. A saved size larger than its screen is cut to fit.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, Monitor, Runtime, WebviewWindow, Window,
    WindowEvent,
};

/// The file name inside the app data folder, beside the shell settings.
pub const PLACE_FILE: &str = "window-place.json";

const MAIN_WINDOW: &str = "main";

/// How much of the title bar must lie on a screen's usable area (below the
/// menu bar, clear of the Dock) for a saved place to count: all of its height
/// and enough of its width to see the window and drag it.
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

/// A connected screen's usable area, in points: its frame less the menu bar
/// and the Dock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The saved place to restore, or `None` to keep the centred default: when the
/// place is smaller than the window's minimum, or no screen shows enough of its
/// title bar to see and drag it (the screen it was on is gone, or moved). A
/// place larger than the screen that shows its title bar is cut to that screen.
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
    let across = |screen: &Screen| {
        (saved.x + saved.width).min(screen.x + screen.width) - saved.x.max(screen.x)
    };
    let screen = screens
        .iter()
        .filter(|screen| {
            across(screen) >= grab
                && saved.y >= screen.y
                && saved.y + TITLE_BAR_HEIGHT <= screen.y + screen.height
        })
        .max_by(|a, b| across(a).total_cmp(&across(b)))?;
    Some(Place {
        width: saved.width.min(screen.width).max(min_width),
        height: saved.height.min(screen.height).max(min_height),
        ..saved
    })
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
    /// A move or resize not yet written.
    changed: AtomicBool,
}

/// Puts the main window back where it was, shows it (it starts hidden, so it
/// never flashes at the default place), and starts following it.
pub fn start<R: Runtime>(app: &AppHandle<R>, data_dir: &Path) {
    let path = data_dir.join(PLACE_FILE);
    let window = app.get_webview_window(MAIN_WINDOW);
    let restored = match (&window, load_place(&path)) {
        (Some(window), Some(saved)) => restore(app, window, saved),
        _ => None,
    };
    // The window applies a new frame a moment later, so the restored place is
    // the one to keep until the window reports a move.
    let place = restored.or_else(|| {
        window
            .as_ref()
            .and_then(|window| current_place(&window.as_ref().window()))
    });
    if let Some(window) = &window {
        let _ = window.show();
    }
    app.manage(Followed {
        path,
        place: Mutex::new(place),
        changed: AtomicBool::new(false),
    });
    // Moves and resizes reach the file within a second, so a crash or a forced
    // quit keeps them too.
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Some(followed) = app.try_state::<Followed>()
                && followed.changed.swap(false, Ordering::Relaxed)
            {
                write(&followed);
            }
        }
    });
}

fn restore<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    saved: Place,
) -> Option<Place> {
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
    let place = restorable(saved, &screens, min_width, min_height)?;
    let _ = window.set_size(LogicalSize::new(place.width, place.height));
    let _ = window.set_position(LogicalPosition::new(place.x, place.y));
    Some(place)
}

fn screen_of(monitor: &Monitor) -> Screen {
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let position = area.position.to_logical::<f64>(scale);
    let size = area.size.to_logical::<f64>(scale);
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
                followed.changed.store(true, Ordering::Relaxed);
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

/// Written under the lock, so two writers never share the partial file.
fn write(followed: &Followed) {
    let place = followed.place.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(place) = *place
        && let Err(error) = save_place(&followed.path, &place)
    {
        eprintln!("Tasknotes could not keep the window's place: {error}");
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
    fn a_place_larger_than_its_screen_is_cut_to_fit() {
        // Made large on the external screen, which is gone now.
        let saved = place(100.0, 100.0, 2400.0, 1350.0);
        assert_eq!(
            restorable(saved, &[LAPTOP], 760.0, 540.0),
            Some(place(100.0, 100.0, 1512.0, 982.0))
        );
        // Never below the minimum, even on a smaller screen.
        let tiny = Screen {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 500.0,
        };
        assert_eq!(
            restorable(place(10.0, 10.0, 900.0, 640.0), &[tiny], 760.0, 540.0),
            Some(place(10.0, 10.0, 760.0, 540.0))
        );
    }

    #[test]
    fn the_whole_title_bar_must_be_in_the_usable_area() {
        // 4 points of title bar left above the Dock.
        assert_eq!(
            restorable(place(200.0, 978.0, 900.0, 640.0), &[LAPTOP], 760.0, 540.0),
            None
        );
        // Under the menu bar: the usable area starts below it.
        let below_menu_bar = Screen {
            y: 33.0,
            height: 949.0,
            ..LAPTOP
        };
        assert_eq!(
            restorable(
                place(200.0, 20.0, 900.0, 640.0),
                &[below_menu_bar],
                760.0,
                540.0
            ),
            None
        );
        let snug = place(200.0, 33.0, 900.0, 640.0);
        assert_eq!(
            restorable(snug, &[below_menu_bar], 760.0, 540.0),
            Some(snug)
        );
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
