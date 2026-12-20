//! Main-thread timing. Anything that blocks the UI thread long enough to be felt is logged, so a
//! slow start or a "Not responding" freeze names its cause in the dev log.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Last time (ms since the epoch) the UI thread finished a tick.
static BEAT: AtomicU64 = AtomicU64::new(0);
/// What the UI thread was last doing (workspace or step), for the watchdog's report.
static DOING: Mutex<&'static str> = Mutex::new("starting");

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Run `f` and log how long it took when it is slow enough to notice (over 40 ms).
pub fn timed<T>(what: &'static str, f: impl FnOnce() -> T) -> T {
    doing(what);
    let start = Instant::now();
    let out = f();
    let ms = start.elapsed().as_millis();
    if ms >= 40 {
        log::info!("startup: {what} took {ms} ms");
    }
    out
}

/// Log a main-thread stall: one tick or update that held the UI thread for `ms` milliseconds.
pub fn stall(what: &str, start: Instant) {
    let ms = start.elapsed().as_millis();
    if ms >= 250 {
        log::warn!("main thread busy {ms} ms in {what}");
    }
}

/// CWXB-253: one step of the app tick. While it runs the watchdog names it (instead of the last
/// workspace drawn); when it ends after 150 ms or more it is logged with its time, so a freeze
/// report says which step held the UI thread.
pub struct Step {
    what: &'static str,
    start: Instant,
}

pub fn step(what: &'static str) -> Step {
    doing(what);
    Step { what, start: Instant::now() }
}

impl Drop for Step {
    fn drop(&mut self) {
        let ms = self.start.elapsed().as_millis();
        if ms >= 150 {
            log::warn!("slow app tick step: {} took {ms} ms", self.what);
        }
    }
}

/// Note what the UI thread is about to do.
pub fn doing(what: &'static str) {
    if let Ok(mut d) = DOING.lock() {
        *d = what;
    }
}

/// The UI thread is alive (called from the app tick).
pub fn beat() {
    BEAT.store(now_ms(), Ordering::Relaxed);
}

/// A background thread that logs whenever the UI thread stops ticking for over 2 s (what Windows
/// shows as "Not responding"), with what it was last doing, and how long the freeze lasted.
pub fn start_watchdog() {
    beat();
    let _ = std::thread::Builder::new().name("ui-watchdog".into()).spawn(|| {
        let mut frozen_since: Option<u64> = None;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let last = BEAT.load(Ordering::Relaxed);
            let now = now_ms();
            let gap = now.saturating_sub(last);
            let what = DOING.lock().map(|d| *d).unwrap_or("?");
            match frozen_since {
                None if gap >= 2000 => {
                    frozen_since = Some(last);
                    log::warn!("UI thread not responding for {:.1} s (last: {what})", gap as f64 / 1000.0);
                }
                Some(since) if gap < 2000 => {
                    log::warn!("UI thread responding again after {:.1} s (last: {what})", (now.saturating_sub(since)) as f64 / 1000.0);
                    frozen_since = None;
                }
                _ => {}
            }
        }
    });
}
