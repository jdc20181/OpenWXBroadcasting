//! CWXB-244: keep the studio open when a drawing fails.
//!
//! The studio still draws its own previews (graphic thumbnails, Winter Studio maps and model panels,
//! exports of single pictures) on gpui background threads. A panic on one of those threads can't
//! unwind through the Windows thread-pool callback, so Windows ends the whole process. Every such
//! job goes through [`draw`]: a fault becomes "couldn't draw" (None) plus one log line, and the
//! studio stays open.
//!
//! What the guard can't catch: a stack overflow, running out of memory, or a graphics driver
//! fault. Those still close the process. [`opened`] / [`tick`] / [`check_at_start`] notice when the
//! studio closed twice in a row within a minute of opening the same workspace, so the next start
//! says so plainly instead of the owner walking back into the same crash.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long one kind of fault stays quiet in the log after it was reported.
const QUIET: Duration = Duration::from_secs(60);

fn reported() -> &'static Mutex<HashMap<String, Instant>> {
    static R: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// Faults caught since the process started (for tests and the performance panel).
static CAUGHT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn caught() -> u64 {
    CAUGHT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Run one studio drawing or decoding job. A fault in it gives `None`, logs one line (once a
/// minute per `what`) and tells the developer log, instead of closing the studio.
pub fn draw<T>(what: &str, job: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
        Ok(v) => Some(v),
        Err(payload) => {
            CAUGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let detail = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown fault".into());
            let fresh = reported().lock().map(|mut r| {
                let fresh = r.get(what).is_none_or(|at| at.elapsed() >= QUIET);
                if fresh {
                    r.insert(what.to_string(), Instant::now());
                }
                fresh
            });
            if fresh.unwrap_or(true) {
                log::error!("couldn't draw {what}: {detail}");
                crate::devlog::push(crate::devlog::Level::Error, "graphics", format!("Couldn't draw {what}; the studio stayed open. The log file has the details"));
            }
            None
        }
    }
}

/// [`draw`] for jobs that already report errors: a fault becomes an ordinary error the caller
/// shows as it shows any other ("Export failed: couldn't draw ...").
pub fn draw_result<T>(what: &str, job: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    draw(what, job).unwrap_or_else(|| Err(anyhow::anyhow!("couldn't draw {what}; the log file has the details")))
}

// ---- Closed twice right after opening a workspace -------------------------------------------

/// How soon after opening a workspace a close counts as "it closed on opening".
const OPEN_WINDOW: Duration = Duration::from_secs(60);

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Marks {
    /// The workspace open less than a minute when this file was last written; cleared once the
    /// minute is up, on leaving it, and on a clean close.
    #[serde(default)]
    open: Option<String>,
    /// Workspaces the previous starts closed on, most recent last (at most two kept).
    #[serde(default)]
    closed_on: Vec<String>,
}

fn marks_path() -> std::path::PathBuf {
    super::run_dir().join("workspace-open.json")
}

fn read_marks(path: &std::path::Path) -> Marks {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_marks(path: &std::path::Path, marks: &Marks) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string(marks) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn armed() -> &'static Mutex<Option<Instant>> {
    static A: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    A.get_or_init(Default::default)
}

/// The studio switched to `workspace` (its label). Remembered for a minute.
pub fn opened(workspace: &str) {
    opened_in(&marks_path(), workspace);
    if let Ok(mut a) = armed().lock() {
        *a = Some(Instant::now());
    }
}

fn opened_in(path: &std::path::Path, workspace: &str) {
    let mut marks = read_marks(path);
    marks.open = Some(workspace.to_string());
    write_marks(path, &marks);
}

/// Called every tick: once the workspace has been open a minute, it didn't close on opening.
pub fn tick() {
    let due = armed().lock().map(|mut a| match *a {
        Some(at) if at.elapsed() >= OPEN_WINDOW => {
            *a = None;
            true
        }
        _ => false,
    });
    if due.unwrap_or(false) {
        settle_in(&marks_path());
    }
}

/// A clean close: nothing was left open.
pub fn clean_close() {
    settle_in(&marks_path());
}

fn settle_in(path: &std::path::Path) {
    let mut marks = read_marks(path);
    if marks.open.take().is_some() || !marks.closed_on.is_empty() {
        marks.closed_on.clear();
        write_marks(path, &marks);
    }
}

/// At start-up: the workspace the studio closed on twice in a row, within a minute of opening it
/// each time, if it did. The studio then opens on Map Studio and says so.
pub fn check_at_start() -> Option<String> {
    check_in(&marks_path())
}

fn check_in(path: &std::path::Path) -> Option<String> {
    let mut marks = read_marks(path);
    let Some(ws) = marks.open.take() else {
        // The last run didn't close on opening a workspace: the count starts again.
        if !marks.closed_on.is_empty() {
            marks.closed_on.clear();
            write_marks(path, &marks);
        }
        return None;
    };
    marks.closed_on.push(ws.clone());
    let n = marks.closed_on.len();
    let twice = n >= 2 && marks.closed_on[n - 2] == ws;
    if twice {
        marks.closed_on.clear();
    } else if n > 2 {
        marks.closed_on.drain(..n - 2);
    }
    write_marks(path, &marks);
    twice.then_some(ws)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_is_caught_and_the_rest_runs() {
        let before = caught();
        let r: Option<u32> = draw("test layer", || panic!("deliberate test fault"));
        assert!(r.is_none());
        assert_eq!(draw("test layer", || 7), Some(7));
        assert!(caught() > before);
    }

    #[test]
    fn a_fault_on_a_background_thread_does_not_end_the_process() {
        let handle = std::thread::spawn(|| draw("thread test", || -> u8 { panic!("deliberate") }));
        assert_eq!(handle.join().ok(), Some(None));
    }

    #[test]
    fn closed_twice_on_the_same_workspace_is_noticed() {
        let dir = std::env::temp_dir().join(format!("cwx-guard-{}", std::process::id()));
        let path = dir.join("marks.json");
        let _ = std::fs::remove_file(&path);
        // First crash on opening Winter Studio: not yet.
        opened_in(&path, "Winter Studio");
        assert_eq!(check_in(&path), None);
        // Second in a row: noticed, and the count starts again.
        opened_in(&path, "Winter Studio");
        assert_eq!(check_in(&path).as_deref(), Some("Winter Studio"));
        opened_in(&path, "Winter Studio");
        assert_eq!(check_in(&path), None);
        // A run that settled in between resets the count.
        settle_in(&path);
        assert_eq!(check_in(&path), None);
        opened_in(&path, "Winter Studio");
        assert_eq!(check_in(&path), None);
        // A different workspace doesn't count as "the same".
        opened_in(&path, "Graphics");
        assert_eq!(check_in(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
