//! Remember windows across monitors (CWXB-125): the studio and Program output windows reopen
//! on the same monitor, at the same size and place, maximised or full screen as they were.
//! Kept in "Window places.json" in the library, apart from Settings so a window drag never
//! rewrites the settings file. A saved place that no longer lands on any connected monitor
//! (a monitor was unplugged) is ignored and the window opens in its usual place.

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};

use gpui_kit::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Place {
    /// 0 = windowed, 1 = maximised, 2 = full screen.
    pub state: u8,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Saved {
    place: Place,
    /// Monitor id (platform UUID) the window was on.
    display: String,
}

fn path() -> std::path::PathBuf {
    crate::config::LibraryPaths::get().root.join("Window places.json")
}

fn table() -> &'static Mutex<BTreeMap<String, Saved>> {
    static T: OnceLock<Mutex<BTreeMap<String, Saved>>> = OnceLock::new();
    T.get_or_init(|| {
        let saved = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Mutex::new(saved)
    })
}

/// Windows this process moved (only these are written back).
fn touched() -> &'static Mutex<std::collections::BTreeSet<String>> {
    static T: OnceLock<Mutex<std::collections::BTreeSet<String>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

/// The visible width and height of a place on a monitor (0 when it misses that monitor).
pub fn visible(place: &Place, monitor: (f32, f32, f32, f32)) -> (f32, f32) {
    let (mx, my, mw, mh) = monitor;
    let w = (place.x + place.w).min(mx + mw) - place.x.max(mx);
    let h = (place.y + place.h).min(my + mh) - place.y.max(my);
    (w.max(0.0), h.max(0.0))
}

/// Whether enough of a saved place is on one of these monitors to grab the window (at least
/// 120 x 60 pixels: a title bar's worth).
pub fn usable(place: &Place, monitors: &[(f32, f32, f32, f32)]) -> bool {
    place.w >= 200.0 && place.h >= 150.0 && monitors.iter().any(|m| visible(place, *m).0 >= 120.0 && visible(place, *m).1 >= 60.0)
}

fn rect(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
}

/// Where to open the window called `name`: the saved place when it still fits a connected
/// monitor, otherwise `fallback`. Also the monitor to open it on.
pub fn open_bounds(name: &str, fallback: WindowBounds, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let Some(saved) = table().lock().ok().and_then(|t| t.get(name).cloned()) else { return (fallback, None) };
    let displays = cx.displays();
    let monitors: Vec<_> = displays.iter().map(|d| rect(d.bounds())).collect();
    if !usable(&saved.place, &monitors) {
        return (fallback, None);
    }
    let display = displays.iter().find(|d| d.uuid().map(|u| u.to_string()).ok().as_deref() == Some(saved.display.as_str())).map(|d| d.id());
    let p = saved.place;
    let bounds = Bounds { origin: point(px(p.x), px(p.y)), size: size(px(p.w), px(p.h)) };
    let wb = match p.state {
        1 => WindowBounds::Maximized(bounds),
        2 => WindowBounds::Fullscreen(bounds),
        _ => WindowBounds::Windowed(bounds),
    };
    (wb, display)
}

/// Note where the window is now (called when it moves or resizes). The file is written a
/// second after the last change, so a drag costs one write.
pub fn remember(name: &str, window: &Window, cx: &App) {
    let (state, b) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (0, b),
        WindowBounds::Maximized(b) => (1, b),
        WindowBounds::Fullscreen(b) => (2, b),
    };
    let (x, y, w, h) = rect(b);
    let display = window.display(cx).and_then(|d| d.uuid().ok()).map(|u| u.to_string()).unwrap_or_default();
    let saved = Saved { place: Place { state, x, y, w, h }, display };
    let Ok(mut t) = table().lock() else { return };
    if t.get(name) == Some(&saved) {
        return;
    }
    t.insert(name.to_string(), saved);
    drop(t);
    if let Ok(mut m) = touched().lock() {
        m.insert(name.to_string());
    }
    static PENDING: AtomicBool = AtomicBool::new(false);
    if !PENDING.swap(true, Ordering::SeqCst) {
        let _ = std::thread::Builder::new().name("window-places".into()).spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            PENDING.store(false, Ordering::SeqCst);
            // The studio and the on-air process (Program window) both save here: start from the
            // file as it is now and put only this process's windows over it.
            let json = table().lock().ok().and_then(|t| {
                let mut merged: BTreeMap<String, Saved> = std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
                let mine = touched().lock().map(|m| m.clone()).unwrap_or_default();
                for name in mine {
                    if let Some(v) = t.get(&name) {
                        merged.insert(name, v.clone());
                    }
                }
                serde_json::to_string_pretty(&merged).ok()
            });
            if let Some(json) = json {
                let _ = std::fs::write(path(), json);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{usable, Place};

    #[test]
    fn saved_places_need_a_connected_monitor() {
        let left = (-1920.0, 0.0, 1920.0, 1080.0);
        let main = (0.0, 0.0, 2560.0, 1440.0);
        let on_left = Place { state: 0, x: -1500.0, y: 100.0, w: 1280.0, h: 720.0 };
        assert!(usable(&on_left, &[left, main]));
        // The left monitor was unplugged: the window opens in its usual place instead.
        assert!(!usable(&on_left, &[main]));
        // A sliver on screen is not enough to grab the window.
        let sliver = Place { state: 0, x: 2550.0, y: 100.0, w: 1280.0, h: 720.0 };
        assert!(!usable(&sliver, &[main]));
        assert!(!usable(&Place { w: 50.0, h: 40.0, ..on_left }, &[left, main]));
    }
}
